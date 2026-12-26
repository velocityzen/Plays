//! A renderer for DLNA senders to play to, as a TV or a set-top box has:
//! announced over SSDP on every network (`announce`), it gives its
//! description, takes the actions senders ask of its services, and sends
//! events to those that subscribe. What it does is its owner's (`Owner`),
//! which is told what a sender asks, does it or refuses it, and says what
//! it does now, as each answer and event then says. PlayCast's DLNA
//! devices are its owners, and so is the tests' fake.

use std::io;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use network::clock::{self, Clock};
use network::listening::{Listener, Stopper};
use network::lock;

pub use crate::announce::Announced;
use crate::http::{self, Deadline, Message, Url};
use crate::media::{self, Capability, TransportState};
use crate::services::Offered;
use crate::session::token;
use crate::soap::{self, Fault};
use crate::ssdp::{GROUP, MEDIA_RENDERER};
use crate::xml::escape;

/// How long a sender has to send a request, and to take the answer.
const REQUEST: Duration = Duration::from_secs(10);
/// How long a subscriber has to take an event.
const EVENT: Duration = Duration::from_secs(2);
/// How long its adverts and its subscriptions last.
const MAX_AGE: Duration = Duration::from_secs(1800);
const SUBSCRIPTION: Duration = Duration::from_secs(300);
/// How loud the loudest is.
const LOUDEST: u32 = 100;

/// What it is.
#[derive(Clone, Debug)]
pub struct Config {
    /// Its UDN, `uuid:…`, which senders know it by.
    pub udn: String,
    /// What senders list it as.
    pub name: String,
    pub manufacturer: String,
    pub model: String,
    /// Whether it sends events: one that doesn't is asked.
    pub evented: bool,
    /// Where it takes connections, on any port for 0.
    pub address: SocketAddr,
    /// How long its subscriptions last, and when it's announced again, go
    /// by it.
    pub clock: Clock,
}

/// An action it was asked to do.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Call {
    /// The service's type.
    pub service: String,
    pub action: String,
    pub args: Vec<(String, String)>,
    /// When it was asked.
    pub at: Instant,
}

impl Call {
    pub fn arg(&self, name: &str) -> Option<&str> {
        self.args
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// What a seek is by.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SeekBy {
    /// `REL_TIME`: the time in the track.
    Track,
    /// `ABS_TIME`: the time in all of the media, which for one track is
    /// the same.
    Media,
}

/// What a sender tells it to do.
#[derive(Clone, PartialEq, Debug)]
pub enum Told {
    /// To have `url` to play, which `Play` then plays; none if it's empty.
    /// `metadata` is the DIDL-Lite given with it, which
    /// [`Described`](crate::Described) reads.
    Set {
        url: String,
        metadata: String,
    },
    /// To go on to `url` by itself once what it plays ends: to nothing if
    /// it's empty. From then on it's what it was given to play
    /// (`Playback::url`).
    Next {
        url: String,
        metadata: String,
    },
    Play,
    Pause,
    Stop,
    /// To go `to` seconds in.
    Seek {
        by: SeekBy,
        to: f64,
    },
    /// 0 to 100.
    Volume(u32),
    Muted(bool),
}

/// What else it hears.
#[derive(Clone, PartialEq, Debug)]
pub enum Heard {
    /// An action, before it's done or refused.
    Asked(Call),
    /// A sender `at` an address subscribed to a service's events.
    Subscribed {
        sid: String,
        /// The service's type.
        service: String,
        /// Where its events go.
        callback: String,
        at: IpAddr,
    },
    Renewed {
        sid: String,
    },
    /// A subscription is over: `unsubscribed`, or lapsed, as when its
    /// sender is gone.
    Gone {
        sid: String,
        unsubscribed: bool,
    },
}

/// What it answers.
#[derive(Clone, Copy, Debug)]
pub enum Answering<'a> {
    Action(&'a Call),
    /// A subscription, new or renewed.
    Subscription {
        renewed: bool,
    },
}

/// What its owner does now.
#[derive(Clone, PartialEq, Debug)]
pub struct Playback {
    /// What it was given to play, and the DIDL-Lite with it; empty for
    /// nothing.
    pub url: String,
    pub metadata: String,
    /// The track it says it plays, where that isn't `url`.
    pub track: Option<String>,
    /// What it was given to play next, and the DIDL-Lite with it; empty for
    /// nothing.
    pub next_url: String,
    pub next_metadata: String,
    pub state: TransportState,
    /// Whether it stopped because it couldn't play it.
    pub failed: bool,
    /// Seconds.
    pub position: f64,
    pub duration: f64,
    /// 0 to 100.
    pub volume: u32,
    pub muted: bool,
}

/// Whose receiver it is: what does what senders ask. Each is called on the
/// thread that serves the sender, one action at a time, with nothing of
/// the receiver's locked but by `playback` and `events_arrive`, which must
/// not call it back.
pub trait Owner: Send + Sync + 'static {
    /// Do what a sender tells it to, or say why not.
    fn told(&self, told: Told) -> Result<(), Fault>;

    /// What it does now.
    fn playback(&self) -> Playback;

    /// What it plays: ConnectionManager's sink protocol info, its entries
    /// separated by commas.
    fn sink(&self) -> String;

    fn heard(&self, _heard: Heard) {}

    /// Called as it's about to answer, with what's asked done: it answers
    /// once this returns.
    fn deliver(&self, _answering: Answering<'_>) {}

    /// How long a subscription lasts from when it's made or renewed.
    fn subscription(&self) -> Duration {
        SUBSCRIPTION
    }

    /// Whether its events reach those subscribed.
    fn events_arrive(&self) -> bool {
        true
    }

    /// Whether it answers a search for what it is, as it hears one.
    fn answers_search(&self) -> bool {
        true
    }

    /// How long an advert or an answer to a search holds.
    fn max_age(&self) -> Duration {
        MAX_AGE
    }
}

/// Someone subscribed to a service's events.
struct Subscription {
    sid: String,
    service: Offered,
    callback: Url,
    /// The number of its next event.
    seq: u32,
    /// The last it was told: told again only what's changed.
    told: String,
    expires: Instant,
}

/// What the thread that sends events is sent.
enum Sending {
    Event(Event),
    /// Nothing more: it's stopped.
    Stop,
    /// Say so once those before it are sent.
    #[cfg(any(test, feature = "fake"))]
    Told(std::sync::mpsc::Sender<()>),
}

/// An event to send.
struct Event {
    sid: String,
    callback: Url,
    seq: u32,
    body: String,
}

pub(crate) struct Shared {
    pub(crate) config: Config,
    /// What senders list it as now.
    name: Mutex<String>,
    /// Where it takes connections.
    pub(crate) address: SocketAddr,
    pub(crate) owner: Arc<dyn Owner>,
    /// Held as an action is done, and as it's answered with the events it
    /// brings queued: so the events of one asked once another is answered
    /// come after that one's.
    turn: Mutex<()>,
    subscriptions: Mutex<Vec<Subscription>>,
    events: clock::Sender<Sending>,
    /// Set as it stops, for its threads to end.
    stopping: AtomicBool,
}

/// What a request is answered with.
struct Reply {
    status: u16,
    headers: Vec<(&'static str, String)>,
    body: String,
}

impl Reply {
    fn status(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: String::new(),
        }
    }

    fn xml(body: String) -> Self {
        Self {
            headers: vec![("Content-Type", "text/xml; charset=\"utf-8\"".into())],
            body,
            ..Self::status(200)
        }
    }

    fn send(&self, stream: &TcpStream) {
        let headers: Vec<(&str, &str)> = self
            .headers
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        if let Err(err) = http::respond(stream, self.status, &headers, self.body.as_bytes()) {
            log::debug!("dlna receiver: answering: {err}");
        }
    }
}

/// An action's answer: what it gives, by name; or the number and the words
/// of the fault it's refused with.
type Done = Result<Vec<(&'static str, String)>, (u16, String)>;

fn fault(fault: Fault, service: Offered) -> (u16, String) {
    (fault.code(service.kind()), fault.said().to_owned())
}

/// The LastChange event of `service`, saying what `playback` says.
pub(crate) fn last_change(service: Offered, playback: &Playback) -> String {
    let (namespace, instance) = match service {
        Offered::RenderingControl => (
            "RCS",
            format!(
                "<Volume channel=\"Master\" val=\"{}\"/><Volume channel=\"LF\" val=\"0\"/>\
                 <Mute channel=\"Master\" val=\"{}\"/>",
                playback.volume,
                u8::from(playback.muted)
            ),
        ),
        _ => (
            "AVT",
            format!(
                "<TransportState val=\"{}\"/><TransportStatus val=\"{}\"/>\
                 <AVTransportURI val=\"{}\"/><CurrentTrackURI val=\"{}\"/>\
                 <NextAVTransportURI val=\"{}\"/><CurrentTrackDuration val=\"{}\"/>",
                escape(playback.state.name()),
                transport_status(playback),
                escape(&playback.url),
                escape(&playback.url),
                escape(&playback.next_url),
                media::clock(playback.duration)
            ),
        ),
    };
    let event = format!(
        "<Event xmlns=\"urn:schemas-upnp-org:metadata-1-0/{namespace}/\">\
         <InstanceID val=\"0\">{instance}</InstanceID></Event>"
    );
    format!(
        "<?xml version=\"1.0\"?><e:propertyset xmlns:e=\"urn:schemas-upnp-org:event-1-0\">\
         <e:property><LastChange>{}</LastChange></e:property></e:propertyset>",
        escape(&event)
    )
}

fn transport_status(playback: &Playback) -> &'static str {
    match playback.failed {
        true => "ERROR_OCCURRED",
        false => "OK",
    }
}

impl Shared {
    pub(crate) fn stopping(&self) -> bool {
        self.stopping.load(Ordering::Relaxed)
    }

    /// Where its description is, at `ip`: without the zone, which is this
    /// computer's own.
    pub(crate) fn location(&self, ip: IpAddr) -> String {
        format!(
            "http://{}/description.xml",
            SocketAddr::new(ip, self.address.port())
        )
    }

    /// Its description.
    fn description(&self) -> String {
        let services: String = Offered::ALL
            .into_iter()
            .map(|service| {
                let name = service.name();
                let events = match self.config.evented && service.is_evented() {
                    true => format!("/{name}/event"),
                    false => String::new(),
                };
                format!(
                    "<service><serviceType>{}</serviceType>\
                     <serviceId>urn:upnp-org:serviceId:{name}</serviceId>\
                     <SCPDURL>/{name}/scpd.xml</SCPDURL>\
                     <controlURL>/{name}/control</controlURL>\
                     <eventSubURL>{events}</eventSubURL></service>",
                    service.kind()
                )
            })
            .collect();
        format!(
            "<?xml version=\"1.0\"?>\
             <root xmlns=\"urn:schemas-upnp-org:device-1-0\">\
             <specVersion><major>1</major><minor>0</minor></specVersion><device>\
             <deviceType>{MEDIA_RENDERER}</deviceType><friendlyName>{}</friendlyName>\
             <manufacturer>{}</manufacturer><modelName>{}</modelName><UDN>{}</UDN>\
             <dlna:X_DLNADOC xmlns:dlna=\"urn:schemas-dlna-org:device-1-0\">DMR-1.50\
             </dlna:X_DLNADOC><serviceList>{services}</serviceList></device></root>",
            escape(&lock(&self.name)),
            escape(&self.config.manufacturer),
            escape(&self.config.model),
            escape(&self.config.udn),
        )
    }

    /// Serve the one request on `stream`, from a sender at `from`.
    fn serve(&self, stream: &TcpStream, from: IpAddr) {
        let _ = stream.set_write_timeout(Some(REQUEST));
        let message = match Message::read(Deadline::new(stream, REQUEST), false) {
            Ok(message) => message,
            Err(err) => {
                log::debug!("dlna receiver: from {from}: {err}");
                return;
            }
        };
        let Some((method, path)) = message.head.request() else {
            return Reply::status(400).send(stream);
        };
        match (method, Offered::at(path)) {
            ("GET", None) if path == "/description.xml" => {
                Reply::xml(self.description()).send(stream);
            }
            ("GET", Some((service, "scpd.xml"))) => {
                Reply::xml(service.description()).send(stream);
            }
            ("POST", Some((service, "control"))) => self.control(service, &message, stream),
            ("SUBSCRIBE", Some((service, "event")))
                if self.config.evented && service.is_evented() =>
            {
                self.subscribe(service, &message, stream, from);
            }
            ("UNSUBSCRIBE", Some((_, "event"))) => {
                let sid = message.header("SID").unwrap_or_default();
                let status = if self.end(sid, true) { 200 } else { 412 };
                Reply::status(status).send(stream);
            }
            _ => Reply::status(404).send(stream),
        }
    }

    /// Do the action `message` asks of `service`, and answer it, then have
    /// the events of what it changed sent.
    fn control(&self, service: Offered, message: &Message, stream: &TcpStream) {
        let call = soap::read_call(message);
        let done = {
            let _turn = lock(&self.turn);
            match &call {
                Some(call) => self.act(service, call),
                None => Err(fault(Fault::InvalidAction, service)),
            }
        };
        let reply = match (&call, &done) {
            (Some(call), Ok(given)) => {
                let given: Vec<(&str, &str)> = given
                    .iter()
                    .map(|(name, value)| (*name, value.as_str()))
                    .collect();
                Reply::xml(soap::answer(service.kind(), &call.action, &given))
            }
            (_, Err((code, said))) => {
                log::info!("dlna receiver: refused with {code}, {said}: {call:?}");
                Reply {
                    status: 500,
                    ..Reply::xml(soap::fault(*code, said))
                }
            }
            (None, Ok(_)) => return,
        };
        if let Some(call) = &call {
            self.owner.deliver(Answering::Action(call));
        }
        let _turn = lock(&self.turn);
        reply.send(stream);
        // What only asks changes nothing.
        let told = call.and_then(|call| service.action(&call.action));
        if done.is_ok() && told.is_some_and(|action| action.gives.is_empty()) {
            self.tell(Some(service), None);
        }
    }

    /// Do `call` of `service`.
    fn act(&self, service: Offered, call: &Call) -> Done {
        self.owner.heard(Heard::Asked(call.clone()));
        let refused = |why: Fault| Err(fault(why, service));
        if call.service != service.kind() {
            return refused(Fault::InvalidAction);
        }
        let Some(action) = service.action(&call.action) else {
            return refused(Fault::InvalidAction);
        };
        if action
            .takes
            .iter()
            .any(|(name, _)| call.arg(name).is_none())
        {
            return refused(Fault::InvalidArgs);
        }
        if call.arg("InstanceID").is_some_and(|id| id.trim() != "0") {
            return refused(Fault::InvalidInstanceId);
        }
        let arg = |name: &str| call.arg(name).unwrap_or_default();
        let told = match action.name {
            "SetAVTransportURI" => Told::Set {
                url: arg("CurrentURI").trim().to_owned(),
                metadata: arg("CurrentURIMetaData").to_owned(),
            },
            "SetNextAVTransportURI" => Told::Next {
                url: arg("NextURI").trim().to_owned(),
                metadata: arg("NextURIMetaData").to_owned(),
            },
            "Play" if !matches!(arg("Speed").trim(), "1" | "1/1") => {
                return refused(Fault::PlaySpeedNotSupported);
            }
            "Play" => Told::Play,
            "Pause" => Told::Pause,
            "Stop" => Told::Stop,
            "Seek" => {
                let by = match arg("Unit").trim() {
                    "REL_TIME" => SeekBy::Track,
                    "ABS_TIME" => SeekBy::Media,
                    _ => return refused(Fault::SeekModeNotSupported),
                };
                let target = arg("Target");
                match media::seconds(target) {
                    // None goes back from where it is.
                    Some(to) if !target.contains('-') => Told::Seek { by, to },
                    _ => return refused(Fault::IllegalSeekTarget),
                }
            }
            "SetVolume" => match arg("DesiredVolume").trim().parse() {
                Ok(volume) if volume <= LOUDEST => Told::Volume(volume),
                Ok(_) => return refused(Fault::InvalidValue),
                Err(_) => return refused(Fault::InvalidArgs),
            },
            "SetMute" => match arg("DesiredMute").trim() {
                "1" | "true" | "yes" => Told::Muted(true),
                "0" | "false" | "no" => Told::Muted(false),
                _ => return refused(Fault::InvalidArgs),
            },
            asked => return Ok(self.says(asked)),
        };
        match self.owner.told(told) {
            Ok(()) => Ok(Vec::new()),
            Err(why) => refused(why),
        }
    }

    /// What it answers an action that only asks.
    fn says(&self, asked: &str) -> Vec<(&'static str, String)> {
        if asked == "GetProtocolInfo" {
            // One after another, however its owner spaces them, a comma in
            // one escaped.
            let sink: Vec<String> = Capability::parse_list(&self.owner.sink())
                .iter()
                .map(|entry| entry.to_string().replace('\\', r"\\").replace(',', r"\,"))
                .collect();
            return vec![("Source", String::new()), ("Sink", sink.join(","))];
        }
        let playback = self.owner.playback();
        let not_implemented = || "NOT_IMPLEMENTED".to_owned();
        // What a counter it doesn't keep reads, as UPnP has it.
        let no_count = || i32::MAX.to_string();
        match asked {
            "GetMediaInfo" => vec![
                ("NrTracks", u8::from(!playback.url.is_empty()).to_string()),
                ("MediaDuration", media::clock(playback.duration)),
                ("CurrentURI", playback.url),
                ("CurrentURIMetaData", playback.metadata),
                ("NextURI", playback.next_url),
                ("NextURIMetaData", playback.next_metadata),
                ("PlayMedium", "NETWORK".into()),
                ("RecordMedium", not_implemented()),
                ("WriteStatus", not_implemented()),
            ],
            "GetTransportInfo" => vec![
                ("CurrentTransportState", playback.state.name().to_owned()),
                (
                    "CurrentTransportStatus",
                    transport_status(&playback).to_owned(),
                ),
                ("CurrentSpeed", "1".into()),
            ],
            "GetPositionInfo" => vec![
                ("Track", "1".into()),
                ("TrackDuration", media::clock_exact(playback.duration)),
                ("TrackMetaData", playback.metadata),
                ("TrackURI", playback.track.unwrap_or(playback.url)),
                // To the millisecond, as Rygel's renderers say it.
                ("RelTime", media::clock_exact(playback.position)),
                ("AbsTime", not_implemented()),
                ("RelCount", no_count()),
                ("AbsCount", no_count()),
            ],
            "GetVolume" => vec![("CurrentVolume", playback.volume.to_string())],
            "GetMute" => vec![("CurrentMute", u8::from(playback.muted).to_string())],
            _ => Vec::new(),
        }
    }

    /// Subscribe the sender at `from` to `service`'s events, or renew the
    /// subscription it names, and answer it; a new one is then sent what
    /// the service says now.
    fn subscribe(&self, service: Offered, message: &Message, stream: &TcpStream, from: IpAddr) {
        let lasts = self.owner.subscription();
        let expires = self.config.clock.now() + lasts;
        let answer = |sid: &str| Reply {
            headers: vec![
                ("SID", sid.to_owned()),
                ("TIMEOUT", format!("Second-{}", lasts.as_secs())),
            ],
            ..Reply::status(200)
        };
        if let Some(sid) = message.header("SID") {
            let known = lock(&self.subscriptions)
                .iter_mut()
                .find(|it| it.sid == sid)
                .map(|it| it.expires = expires)
                .is_some();
            if !known {
                return Reply::status(412).send(stream);
            }
            self.owner.heard(Heard::Renewed {
                sid: sid.to_owned(),
            });
            self.owner
                .deliver(Answering::Subscription { renewed: true });
            return answer(sid).send(stream);
        }
        // Events go only to the sender itself: anyone could have them sent
        // to anyone else.
        let callback = message
            .header("CALLBACK")
            .and_then(|callback| callback.split('>').next())
            .and_then(|callback| Url::parse(callback.trim().trim_start_matches('<')))
            .filter(|callback| callback.host.parse() == Ok(from));
        let (Some(callback), Some("upnp:event")) = (callback, message.header("NT")) else {
            return Reply::status(412).send(stream);
        };
        let sid = {
            let mut subscriptions = lock(&self.subscriptions);
            let sid = format!("uuid:{}", token());
            subscriptions.push(Subscription {
                sid: sid.clone(),
                service,
                callback: callback.clone(),
                seq: 0,
                told: String::new(),
                expires,
            });
            sid
        };
        self.owner.heard(Heard::Subscribed {
            sid: sid.clone(),
            service: service.kind().to_owned(),
            callback: callback.to_string(),
            at: from,
        });
        self.owner
            .deliver(Answering::Subscription { renewed: false });
        let _turn = lock(&self.turn);
        answer(&sid).send(stream);
        self.tell(None, Some(&sid));
    }

    /// End the subscription `sid`: whether there was one.
    fn end(&self, sid: &str, unsubscribed: bool) -> bool {
        let there = {
            let mut subscriptions = lock(&self.subscriptions);
            let before = subscriptions.len();
            subscriptions.retain(|it| it.sid != sid);
            subscriptions.len() < before
        };
        if there {
            self.owner.heard(Heard::Gone {
                sid: sid.to_owned(),
                unsubscribed,
            });
        }
        there
    }

    /// Have those subscribed told what's changed since they were last: to
    /// `service` alone where it's given, and only the one subscribed as
    /// `sid` where that is.
    fn tell(&self, service: Option<Offered>, sid: Option<&str>) {
        let mut subscriptions = lock(&self.subscriptions);
        if subscriptions.is_empty() {
            return;
        }
        let playback = self.owner.playback();
        for to in subscriptions.iter_mut() {
            if service.is_some_and(|service| service != to.service)
                || sid.is_some_and(|sid| sid != to.sid)
            {
                continue;
            }
            let body = last_change(to.service, &playback);
            if body == to.told {
                continue;
            }
            body.clone_into(&mut to.told);
            // Gone once it's stopped.
            let _ = self.events.send(Sending::Event(Event {
                sid: to.sid.clone(),
                callback: to.callback.clone(),
                seq: to.seq,
                body,
            }));
            to.seq += 1;
        }
    }

    /// Send `events` as they come, one at a time, and end the
    /// subscriptions that lapse, till it's stopped.
    fn send_events(&self, events: &clock::Receiver<Sending>) {
        loop {
            let now = self.config.clock.now();
            let next = {
                let subscriptions = lock(&self.subscriptions);
                subscriptions.iter().map(|it| it.expires).min()
            };
            // None to lapse: the first event of the next to subscribe comes.
            let within = next.map_or(Duration::MAX, |next| next.saturating_duration_since(now));
            let event = events.recv_within_from(now, within);
            if self.stopping() {
                return;
            }
            match event {
                Ok(Sending::Event(event)) if self.owner.events_arrive() => event.send(),
                Ok(Sending::Event(_)) => {}
                #[cfg(any(test, feature = "fake"))]
                Ok(Sending::Told(told)) => {
                    let _ = told.send(());
                }
                Err(RecvTimeoutError::Timeout) => self.lapse(),
                Ok(Sending::Stop) | Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// End the subscriptions that weren't renewed in time.
    fn lapse(&self) {
        let now = self.config.clock.now();
        let over: Vec<String> = lock(&self.subscriptions)
            .iter()
            .filter(|it| it.expires <= now)
            .map(|it| it.sid.clone())
            .collect();
        for sid in over {
            log::info!("dlna receiver: {sid} wasn't renewed");
            self.end(&sid, false);
        }
    }
}

impl Event {
    fn send(&self) {
        let seq = self.seq.to_string();
        let sent = http::request(
            "NOTIFY",
            &self.callback,
            &[
                ("Content-Type", "text/xml; charset=\"utf-8\""),
                ("NT", "upnp:event"),
                ("NTS", "upnp:propchange"),
                ("SID", &self.sid),
                ("SEQ", &seq),
            ],
            self.body.as_bytes(),
            EVENT,
        );
        if let Err(err) = sent {
            log::debug!("dlna receiver: an event to {}: {err}", self.callback);
        }
    }
}

/// A renderer, taking senders till it's dropped.
pub struct Receiver {
    pub(crate) shared: Arc<Shared>,
    stopper: Arc<Stopper>,
    accepting: Mutex<Option<JoinHandle<()>>>,
}

impl Receiver {
    /// Take senders as `config` says, for `owner`. It's not found till it's
    /// announced.
    pub fn start(config: Config, owner: Arc<dyn Owner>) -> io::Result<Self> {
        let listener = TcpListener::bind(config.address)?;
        let address = listener.local_addr()?;
        let (listener, stopper) = Listener::new(listener)?;
        let (events, sent) = clock::channel(&config.clock);
        let shared = Arc::new(Shared {
            name: Mutex::new(config.name.clone()),
            config,
            address,
            owner,
            turn: Mutex::default(),
            subscriptions: Mutex::default(),
            events,
            stopping: AtomicBool::new(false),
        });
        let sending = Arc::clone(&shared);
        thread::Builder::new()
            .name("dlna notify".into())
            .spawn(move || sending.send_events(&sent))?;
        let taking = Arc::clone(&shared);
        let accepting = thread::Builder::new()
            .name("dlna receiver".into())
            .spawn(move || accept(&taking, listener))?;
        Ok(Self {
            shared,
            stopper,
            accepting: Mutex::new(Some(accepting)),
        })
    }

    /// Where it takes connections.
    pub fn address(&self) -> SocketAddr {
        self.shared.address
    }

    pub fn udn(&self) -> &str {
        &self.shared.config.udn
    }

    /// Announce it on every network this computer is on, as they come and
    /// go, and answer those searching for it, till what's given back is
    /// dropped, which says it's gone.
    pub fn announce(&self) -> io::Result<Announced> {
        Announced::start(&self.shared, GROUP)
    }

    /// Be listed as `name` from now on: by senders that find it anew, as
    /// when it's announced again.
    pub fn rename(&self, name: &str) {
        name.clone_into(&mut lock(&self.shared.name));
    }

    /// Have those subscribed told what its owner does, if that changed: to
    /// be called with nothing locked that `Owner::playback` locks.
    pub fn changed(&self) {
        self.shared.tell(None, None);
    }

    /// Have `change` change what its owner does, by itself, and those
    /// subscribed told: back once they were. What it was asked till then
    /// is answered, and they're told of that, before: `change` would undo
    /// it unsaid.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn change_and_tell(&self, change: impl FnOnce()) {
        {
            let _turn = lock(&self.shared.turn);
            change();
            self.changed();
        }
        let (told, all_told) = std::sync::mpsc::channel();
        let _ = self.shared.events.send(Sending::Told(told));
        // Stopped, it tells no one.
        let _ = all_told.recv();
    }

    /// Forget who subscribed, as when it's restarted.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn forget_subscriptions(&self) {
        let sids: Vec<String> = lock(&self.shared.subscriptions)
            .iter()
            .map(|it| it.sid.clone())
            .collect();
        for sid in sids {
            self.shared.end(&sid, false);
        }
    }

    /// Go off the network: it takes no more senders, and sends no more
    /// events. What's asked already is answered.
    pub fn stop(&self) {
        if self.shared.stopping.swap(true, Ordering::Relaxed) {
            return;
        }
        let woken = self.stopper.stop();
        let _ = self.shared.events.send(Sending::Stop);
        if let Some(accepting) = lock(&self.accepting).take()
            && woken
        {
            let _ = accepting.join();
        }
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Serve each connection `listener` takes, on a thread of its own, till
/// it's stopped.
fn accept(shared: &Arc<Shared>, mut listener: Listener) {
    while let Some((stream, from)) = listener.take() {
        let serving = Arc::clone(shared);
        let served = thread::Builder::new()
            .name("dlna sender".into())
            .spawn(move || serving.serve(&stream, from));
        if let Err(err) = served {
            log::warn!("dlna receiver: can't serve {from}: {err}");
        }
    }
}

#[cfg(test)]
#[path = "tests/receiver.rs"]
mod tests;
