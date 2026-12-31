//! A renderer that other programs can play to.
//!
//! A [`Receiver`] acts like a TV. It announces itself on the network,
//! describes its services, accepts actions, and sends events to its
//! subscribers. It does not play media itself. Your implementation of
//! [`Owner`] gets each command, carries it out or refuses it, and reports what
//! plays.
//!
//! The state of the receiver is a [`Core`], which contains your owner. You
//! hold the core behind a lock of your own, and implement [`Keeper`] so that
//! the threads of the receiver can reach it.

use std::io;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::mpsc::RecvTimeoutError;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use network::clock::{self, Clock};
use network::listening::{Listener, Stopper};
use network::sync::Stop;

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

/// The description of a receiver.
#[derive(Clone, Debug)]
pub struct Config {
    /// The unique device name, which starts with `uuid:`. Senders recognize
    /// the receiver by it.
    pub udn: String,
    /// The name of the manufacturer.
    pub manufacturer: String,
    /// The name of the model.
    pub model: String,
    /// Whether the receiver sends events. If it is `false`, senders must ask
    /// for its state.
    pub evented: bool,
    /// The address to accept connections at. Port 0 lets the system choose a
    /// port.
    pub address: SocketAddr,
    /// The clock that controls when subscriptions expire, and when
    /// announcements are repeated.
    pub clock: Clock,
}

/// An action that a sender requested.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Call {
    /// The type of the service.
    pub service: String,
    /// The name of the action.
    pub action: String,
    /// The names and values of the arguments.
    pub args: Vec<(String, String)>,
    /// The time of the request.
    pub at: Instant,
}

impl Call {
    /// Returns the value of an argument.
    pub fn arg(&self, name: &str) -> Option<&str> {
        self.args
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// The time that a seek refers to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SeekBy {
    /// The time in the current track (`REL_TIME`).
    Track,
    /// The time in the whole media (`ABS_TIME`). For media with one track,
    /// both are the same.
    Media,
}

/// A command from a sender.
#[derive(Clone, PartialEq, Debug)]
pub enum Told {
    /// Set the current media, without starting it. An empty address removes
    /// the media.
    Set {
        /// The address of the media.
        url: String,
        /// The DIDL-Lite document of the media. Read it with
        /// [`Described::read`](crate::Described::read).
        metadata: String,
    },
    /// Set the media to play after the current media. An empty address removes
    /// it.
    ///
    /// When the receiver starts the next media, [`Playback::url`] must change
    /// to its address.
    Next {
        /// The address of the media.
        url: String,
        /// The DIDL-Lite document of the media. Read it with
        /// [`Described::read`](crate::Described::read).
        metadata: String,
    },
    /// Start or resume playback.
    Play,
    /// Pause playback.
    Pause,
    /// Stop playback.
    Stop,
    /// Move to another position.
    Seek {
        /// The time that the position refers to.
        by: SeekBy,
        /// The new position, in seconds.
        to: f64,
    },
    /// Change the volume, from 0 to 100.
    Volume(u32),
    /// Mute or unmute the sound.
    Muted(bool),
}

/// Something that a receiver reports to its [`Owner`].
#[derive(Clone, PartialEq, Debug)]
pub enum Heard {
    /// A sender requested an action. The receiver has not carried it out yet.
    Asked(Call),
    /// A sender subscribed to the events of a service.
    Subscribed {
        /// The id of the subscription.
        sid: String,
        /// The service's type.
        service: String,
        /// Where its events go.
        callback: String,
        /// The address of the sender.
        at: IpAddr,
    },
    /// A sender renewed its subscription.
    Renewed {
        /// The id of the subscription.
        sid: String,
    },
    /// A subscription ended.
    Gone {
        /// The id of the subscription.
        sid: String,
        /// Whether the sender cancelled the subscription. If it is `false`,
        /// the subscription expired.
        unsubscribed: bool,
    },
}

/// The request that a receiver is about to answer.
#[derive(Clone, Copy, Debug)]
pub enum Answering<'a> {
    /// An action.
    Action(&'a Call),
    /// A subscription.
    Subscription {
        /// Whether an existing subscription was renewed. If it is `false`, the
        /// subscription is new.
        renewed: bool,
    },
}

/// The current state of the playback.
#[derive(Clone, PartialEq, Debug)]
pub struct Playback {
    /// The address of the current media. It is empty if there is none.
    pub url: String,
    /// The DIDL-Lite document of the current media.
    pub metadata: String,
    /// The address of the track to report, if it is not the same as `url`.
    pub track: Option<String>,
    /// The address of the next media. It is empty if there is none.
    pub next_url: String,
    /// The DIDL-Lite document of the next media.
    pub next_metadata: String,
    /// The playback state.
    pub state: TransportState,
    /// Whether playback stopped because of an error.
    pub failed: bool,
    /// The position in seconds.
    pub position: f64,
    /// The duration in seconds.
    pub duration: f64,
    /// The volume, from 0 to 100.
    pub volume: u32,
    /// Whether the sound is muted.
    pub muted: bool,
}

/// Carries out the commands of senders.
///
/// The receiver calls these methods on the thread of the sender, one action at
/// a time, while the [`Keeper`] holds the lock of the [`Core`]. Do not lock the
/// core in them, because this causes a deadlock.
pub trait Owner: Send + 'static {
    /// Carries out a command.
    ///
    /// # Errors
    ///
    /// Returns the UPnP error to send if the command is not possible.
    fn told(&mut self, told: Told) -> Result<(), Fault>;

    /// Returns the name that senders show to the user. A sender sees a new
    /// name when it finds the receiver again.
    fn name(&self) -> String;

    /// Returns the current state of the playback.
    fn playback(&self) -> Playback;

    /// Returns the supported formats, as protocol info entries with commas
    /// between them.
    fn sink(&self) -> String;

    /// Gets a report about something that happened. The default implementation
    /// does nothing.
    fn heard(&mut self, _heard: Heard) {}

    /// Returns the duration of a new or renewed subscription.
    fn subscription(&self) -> Duration {
        SUBSCRIPTION
    }

    /// Returns `true` if the receiver sends events. A test returns `false` to
    /// imitate lost events.
    fn events_arrive(&self) -> bool {
        true
    }

    /// Returns the UPnP error to send in place of the answer to `action`, which
    /// only asks. A test returns one to imitate a renderer that refuses to
    /// answer.
    fn refuses(&self, _action: &str) -> Option<Fault> {
        None
    }

    /// Returns `true` if the receiver answers a search. The receiver calls
    /// this method for each search.
    fn answers_search(&mut self) -> bool {
        true
    }

    /// Returns the time until an announcement or an answer to a search
    /// expires.
    fn max_age(&self) -> Duration {
        MAX_AGE
    }
}

/// Holds the [`Core`] of a receiver behind a lock.
///
/// The threads of the receiver reach the core only through this trait.
pub trait Keeper: Send + Sync + 'static {
    /// The owner in the core.
    type Owner: Owner;

    /// Locks the core, calls `act` with it, and returns the result of `act`.
    fn with<T>(&self, act: impl FnOnce(&mut Core<Self::Owner>) -> T) -> T;

    /// Runs after a request is done and before its answer is sent. The answer
    /// waits until this method returns. The receiver does not hold the core
    /// meanwhile.
    fn deliver(&self, _answering: Answering<'_>) {}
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

/// What a receiver is, and where it takes connections.
pub(crate) struct Site {
    pub(crate) config: Config,
    pub(crate) address: SocketAddr,
}

/// The state of a [`Receiver`]: your owner, and the senders that subscribed to
/// its events.
///
/// You hold it, behind a lock that a [`Keeper`] opens for the threads of the
/// receiver. The receiver answers an action and queues the events of what it
/// changed under one lock. The events of the next action come after them.
pub struct Core<O> {
    /// Your part of the state, which carries out the commands of senders.
    ///
    /// After you change what it does by yourself, call
    /// [`changed`](Self::changed).
    pub owner: O,
    subscriptions: Vec<Subscription>,
    /// To the thread that sends events, from the start of the receiver on.
    events: Option<clock::Sender<Sending>>,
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

impl Site {
    /// Where its description is, at `ip`: without the zone, which is this
    /// computer's own.
    pub(crate) fn location(&self, ip: IpAddr) -> String {
        format!(
            "http://{}/description.xml",
            SocketAddr::new(ip, self.address.port())
        )
    }

    /// Its description, by the `name` it has now.
    fn description(&self, name: &str) -> String {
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
            escape(name),
            escape(&self.config.manufacturer),
            escape(&self.config.model),
            escape(&self.config.udn),
        )
    }
}

/// What each thread that serves a sender needs.
pub(crate) struct Serving<K> {
    pub(crate) site: Arc<Site>,
    pub(crate) keeper: Arc<K>,
}

impl<K> Clone for Serving<K> {
    fn clone(&self) -> Self {
        Self {
            site: Arc::clone(&self.site),
            keeper: Arc::clone(&self.keeper),
        }
    }
}

impl<K: Keeper> Serving<K> {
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
                let name = self.keeper.with(|core| core.owner.name());
                Reply::xml(self.site.description(&name)).send(stream);
            }
            ("GET", Some((service, "scpd.xml"))) => {
                Reply::xml(service.description()).send(stream);
            }
            ("POST", Some((service, "control"))) => self.control(service, &message, stream),
            ("SUBSCRIBE", Some((service, "event")))
                if self.site.config.evented && service.is_evented() =>
            {
                self.subscribe(service, &message, stream, from);
            }
            ("UNSUBSCRIBE", Some((_, "event"))) => {
                let sid = message.header("SID").unwrap_or_default();
                let ended = self.keeper.with(|core| core.end(sid, true));
                Reply::status(if ended { 200 } else { 412 }).send(stream);
            }
            _ => Reply::status(404).send(stream),
        }
    }

    /// Do the action `message` asks of `service`, and answer it, then have
    /// the events of what it changed sent.
    fn control(&self, service: Offered, message: &Message, stream: &TcpStream) {
        let call = soap::read_call(message);
        let done = match &call {
            Some(call) => self.keeper.with(|core| core.act(service, call)),
            None => Err(fault(Fault::InvalidAction, service)),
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
            self.keeper.deliver(Answering::Action(call));
        }
        // What only asks changes nothing.
        let told = call.and_then(|call| service.action(&call.action));
        if done.is_err() || told.is_none_or(|action| !action.gives.is_empty()) {
            return reply.send(stream);
        }
        self.keeper.with(|core| {
            reply.send(stream);
            core.tell(Some(service), None);
        });
    }

    /// Subscribe the sender at `from` to `service`'s events, or renew the
    /// subscription it names, and answer it; a new one is then sent what
    /// the service says now.
    fn subscribe(&self, service: Offered, message: &Message, stream: &TcpStream, from: IpAddr) {
        let now = self.site.config.clock.now();
        let answer = |sid: &str, lasts: Duration| Reply {
            headers: vec![
                ("SID", sid.to_owned()),
                ("TIMEOUT", format!("Second-{}", lasts.as_secs())),
            ],
            ..Reply::status(200)
        };
        if let Some(sid) = message.header("SID") {
            let Some(lasts) = self.keeper.with(|core| core.renew(sid, now)) else {
                return Reply::status(412).send(stream);
            };
            (self.keeper).deliver(Answering::Subscription { renewed: true });
            return answer(sid, lasts).send(stream);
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
        let subscribed = |core: &mut Core<_>| core.subscribe(service, callback, from, now);
        let (sid, lasts) = self.keeper.with(subscribed);
        (self.keeper).deliver(Answering::Subscription { renewed: false });
        self.keeper.with(|core| {
            answer(&sid, lasts).send(stream);
            core.tell(None, Some(&sid));
        });
    }
}

impl<O: Owner> Core<O> {
    /// Creates the state of a receiver without subscribers.
    pub fn new(owner: O) -> Self {
        Self {
            owner,
            subscriptions: Vec::new(),
            events: None,
        }
    }

    /// Sends the state of the [`Owner`] to all subscribers, if it changed.
    pub fn changed(&mut self) {
        self.tell(None, None);
    }

    /// Do `call` of `service`.
    fn act(&mut self, service: Offered, call: &Call) -> Done {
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
            asked => {
                return match self.owner.refuses(asked) {
                    Some(why) => refused(why),
                    None => Ok(self.says(asked)),
                };
            }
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

    /// Renew the subscription `sid` at `now`: how long it lasts from then;
    /// none if there's none.
    fn renew(&mut self, sid: &str, now: Instant) -> Option<Duration> {
        let lasts = self.owner.subscription();
        let known = self.subscriptions.iter_mut().find(|it| it.sid == sid)?;
        known.expires = now + lasts;
        self.owner.heard(Heard::Renewed {
            sid: sid.to_owned(),
        });
        Some(lasts)
    }

    /// Subscribe the sender at `from` to `service`'s events, sent to
    /// `callback`, at `now`: the subscription's id, and how long it lasts.
    fn subscribe(
        &mut self,
        service: Offered,
        callback: Url,
        from: IpAddr,
        now: Instant,
    ) -> (String, Duration) {
        let sid = format!("uuid:{}", token());
        let lasts = self.owner.subscription();
        let sent_to = callback.to_string();
        self.subscriptions.push(Subscription {
            sid: sid.clone(),
            service,
            callback,
            seq: 0,
            told: String::new(),
            expires: now + lasts,
        });
        self.owner.heard(Heard::Subscribed {
            sid: sid.clone(),
            service: service.kind().to_owned(),
            callback: sent_to,
            at: from,
        });
        (sid, lasts)
    }

    /// End the subscription `sid`: whether there was one.
    fn end(&mut self, sid: &str, unsubscribed: bool) -> bool {
        let before = self.subscriptions.len();
        self.subscriptions.retain(|it| it.sid != sid);
        let there = self.subscriptions.len() < before;
        if there {
            self.owner.heard(Heard::Gone {
                sid: sid.to_owned(),
                unsubscribed,
            });
        }
        there
    }

    /// End the subscriptions that weren't renewed by `now`: when the next
    /// lapses, if there's one.
    fn lapse(&mut self, now: Instant) -> Option<Instant> {
        let over: Vec<String> = (self.subscriptions.iter())
            .filter(|it| it.expires <= now)
            .map(|it| it.sid.clone())
            .collect();
        for sid in over {
            log::info!("dlna receiver: {sid} wasn't renewed");
            self.end(&sid, false);
        }
        self.subscriptions.iter().map(|it| it.expires).min()
    }

    /// Forget who subscribed, as when it's restarted.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn forget_subscriptions(&mut self) {
        while let Some(sid) = self.subscriptions.first().map(|it| it.sid.clone()) {
            self.end(&sid, false);
        }
    }

    /// Have those subscribed told what's changed since they were last: to
    /// `service` alone where it's given, and only the one subscribed as
    /// `sid` where that is.
    fn tell(&mut self, service: Option<Offered>, sid: Option<&str>) {
        if self.subscriptions.is_empty() {
            return;
        }
        let playback = self.owner.playback();
        for to in &mut self.subscriptions {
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
            if let Some(events) = &self.events {
                // Gone once it's stopped.
                let _ = events.send(Sending::Event(Event {
                    sid: to.sid.clone(),
                    callback: to.callback.clone(),
                    seq: to.seq,
                    body,
                }));
            }
            to.seq += 1;
        }
    }
}

/// Send `events` as they come, one at a time, and end the subscriptions that
/// lapse, till it's to `stop`.
fn send_events<K: Keeper>(
    keeper: &K,
    clock: &Clock,
    events: &clock::Receiver<Sending>,
    stop: &Stop,
) {
    loop {
        let now = clock.now();
        let next = keeper.with(|core| core.lapse(now));
        // None to lapse: the first event of the next to subscribe comes.
        let within = next.map_or(Duration::MAX, |next| next.saturating_duration_since(now));
        let event = events.recv_within_from(now, within);
        if stop.stopped() {
            return;
        }
        match event {
            Ok(Sending::Event(event)) => {
                if keeper.with(|core| core.owner.events_arrive()) {
                    event.send();
                }
            }
            #[cfg(any(test, feature = "fake"))]
            Ok(Sending::Told(told)) => {
                let _ = told.send(());
            }
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Sending::Stop) | Err(RecvTimeoutError::Disconnected) => return,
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

/// A renderer that accepts senders until it is dropped.
///
/// After that, it accepts no new requests and sends no more events, but it
/// still answers requests that already arrived.
pub struct Receiver<K: Keeper> {
    pub(crate) serving: Serving<K>,
    events: clock::Sender<Sending>,
    /// For the thread that sends events: what's queued isn't sent anymore.
    stop: Arc<Stop>,
    stopper: Arc<Stopper>,
    accepting: Option<JoinHandle<()>>,
}

impl<K: Keeper> Receiver<K> {
    /// Starts to accept senders, and sends their commands to the owner in the
    /// core that `keeper` holds.
    ///
    /// Senders cannot find the receiver until you call
    /// [`announce`](Self::announce).
    ///
    /// # Errors
    ///
    /// Returns an error if the address cannot be used, or if a thread cannot
    /// start.
    pub fn start(config: Config, keeper: Arc<K>) -> io::Result<Self> {
        let listener = TcpListener::bind(config.address)?;
        let address = listener.local_addr()?;
        let (listener, stopper) = Listener::new(listener)?;
        let clock = config.clock.clone();
        let (events, sent) = clock::channel(&clock);
        keeper.with(|core| core.events = Some(events.clone()));
        let serving = Serving {
            site: Arc::new(Site { config, address }),
            keeper: Arc::clone(&keeper),
        };
        let stop = Arc::new(Stop::default());
        let stopping = Arc::clone(&stop);
        // Ended by its channel, where the next can't be started.
        let sending = move || send_events(&*keeper, &clock, &sent, &stopping);
        thread::Builder::new()
            .name("dlna notify".into())
            .spawn(sending)?;
        let taking = serving.clone();
        let accepting = thread::Builder::new()
            .name("dlna receiver".into())
            .spawn(move || accept(&taking, listener));
        let accepting = accepting.inspect_err(|_| {
            let _ = events.send(Sending::Stop);
        })?;
        Ok(Self {
            serving,
            events,
            stop,
            stopper,
            accepting: Some(accepting),
        })
    }

    /// Returns the address of the receiver, with the port that is in use.
    pub fn address(&self) -> SocketAddr {
        self.serving.site.address
    }

    /// Returns the unique device name.
    pub fn udn(&self) -> &str {
        &self.serving.site.config.udn
    }

    /// Announces the receiver on all networks of this computer, and answers
    /// searches.
    ///
    /// This continues until the returned value is dropped.
    ///
    /// # Errors
    ///
    /// Returns an error if no socket can be opened, or if a thread cannot
    /// start.
    pub fn announce(&self) -> io::Result<Announced> {
        Announced::start(&self.serving, GROUP)
    }

    /// Wait till those subscribed were told of all that's queued for them.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn until_told(&self) {
        let (told, all_told) = std::sync::mpsc::channel();
        let _ = self.events.send(Sending::Told(told));
        let _ = all_told.recv();
    }
}

impl<K: Keeper> Drop for Receiver<K> {
    fn drop(&mut self) {
        self.stop.stop();
        let _ = self.events.send(Sending::Stop);
        let woken = self.stopper.stop();
        if let Some(accepting) = self.accepting.take()
            && woken
        {
            let _ = accepting.join();
        }
    }
}

/// Serve each connection `listener` takes, on a thread of its own, till
/// it's stopped.
fn accept<K: Keeper>(serving: &Serving<K>, mut listener: Listener) {
    while let Some((stream, from)) = listener.take() {
        let serving = serving.clone();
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
