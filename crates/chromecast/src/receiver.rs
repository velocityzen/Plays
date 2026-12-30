//! A Cast device that senders can cast to.
//!
//! A [`Receiver`] acts like a Chromecast. It accepts encrypted connections,
//! starts the Default Media Receiver, and handles the messages of senders. It
//! does not play media itself. Your implementation of [`Owner`] gets each
//! command, carries it out or refuses it, and reports what plays.

use std::collections::VecDeque;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Instant;
use std::{io, iter};

use network::clock::{self, Clock};
use network::lock;
use network::mdns::Service;
use rustls::{ServerConfig, ServerConnection};
use serde_json::{Value, json};

use crate::browser::SERVICE;
pub use crate::certificate::Certificate;
use crate::channel::{Came, Channel, Outgoing};
use crate::device::Capabilities;
use crate::identity;
pub use crate::identity::Identity;
use crate::media::{IdleReason, Media, PlayerState, Volume};
use crate::proto::{
    CONNECTION, CastMessage, DEVICE_AUTH, HEARTBEAT, MEDIA, PLATFORM, RECEIVER, kind,
};
use crate::session::{DEFAULT_MEDIA_RECEIVER, HEARTBEAT_EVERY, SILENCE};

/// Who a message to every sender is for.
const EVERYONE: &str = "*";

/// The description of a receiver.
#[derive(Clone, Debug)]
pub struct Config {
    /// The id, which must have 32 hexadecimal digits. Senders recognize the
    /// receiver by it.
    pub id: String,
    /// The name of the model. Senders use it to find out which media the
    /// receiver can play.
    pub model: String,
    /// The features of the receiver.
    pub capabilities: Capabilities,
    /// The certificate for the encrypted connections.
    pub certificate: Certificate,
    /// The permanent identity. Without one, senders recognize the receiver by
    /// its certificate.
    pub identity: Option<Identity>,
    /// The address to accept connections at. Port 0 lets the system choose a
    /// port.
    pub address: SocketAddr,
    /// The clock that controls when the receiver pings its senders, and when
    /// it closes a silent connection.
    pub clock: Clock,
}

/// A message from a sender.
#[derive(Clone, PartialEq, Debug)]
pub struct Received {
    /// The namespace, which says what the message is about.
    pub namespace: String,
    /// The id of the sender.
    pub source: String,
    /// The id of the destination, which is the device or an application.
    pub destination: String,
    /// The content of the message.
    pub payload: Value,
}

/// The application that runs on the receiver. This is always the Default Media
/// Receiver.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct App {
    /// The id of the application session.
    pub session: String,
    /// The id that senders use as the destination of messages to the
    /// application.
    pub transport: String,
}

/// The media that a sender loads.
#[derive(Clone, PartialEq, Debug)]
pub struct Loaded {
    /// The number of the media session.
    pub media_session: u64,
    /// The media to play.
    pub media: Media,
    /// The original media object from the `LOAD` message.
    pub said: Value,
    /// The position where playback starts, in seconds.
    pub start: f64,
    /// Whether playback starts immediately. If it is `false`, the media is
    /// loaded and paused.
    pub autoplay: bool,
    /// The ids of the text tracks to show.
    pub active_tracks: Vec<u32>,
}

/// A command from a sender.
#[derive(Clone, PartialEq, Debug)]
pub enum Told {
    /// Load this media, and replace the current media.
    Load(Box<Loaded>),
    /// Start or resume playback.
    Play,
    /// Pause playback.
    Pause,
    /// Move to this position, in seconds.
    Seek(f64),
    /// Stop playback. The sender asked for it, or the application was closed.
    Stop,
    /// Change the text tracks that are shown.
    Tracks {
        /// The ids of the text tracks to show.
        active: Vec<u32>,
        /// The new style. `None` keeps the current style.
        style: Option<Value>,
    },
    /// Change the volume of the media.
    StreamVolume(Volume),
    /// Change the volume of the device.
    Volume(Volume),
}

/// The error of an [`Owner`] that cannot carry out a command.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Refused;

/// Something that a receiver reports to its [`Owner`].
#[derive(Clone, PartialEq, Debug)]
pub enum Heard {
    /// A sender connected from the address `at`. The connection has the number
    /// `id`.
    Connected { id: u64, at: IpAddr },
    /// A message arrived. The receiver has not answered it yet.
    Message(Received),
    /// A sender started the application.
    Launched(App),
    /// The application was closed.
    Closed,
    /// The connection with the number `id` ended.
    Gone { id: u64 },
}

/// The current state of the loaded media.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Playback {
    /// The state of the player.
    pub state: PlayerState,
    /// The position in seconds.
    pub position: f64,
    /// The duration in seconds. While it is `None`, the receiver reports the
    /// duration that the sender gave.
    pub duration: Option<f64>,
}

/// Carries out the commands of senders.
///
/// The receiver calls these methods on the thread of the sender, one command
/// at a time. If a method locks data of the owner, do not call the receiver
/// while the lock is held, because this can cause a deadlock.
pub trait Owner: Send + Sync + 'static {
    /// Carries out a command.
    ///
    /// # Errors
    ///
    /// Returns [`Refused`] if the command is not possible.
    fn told(&self, told: Told) -> Result<(), Refused>;

    /// Returns the current state of the loaded media.
    fn playback(&self) -> Playback;

    /// Returns the volume of the device.
    fn volume(&self) -> Volume;

    /// Gets a report about something that happened. The default implementation
    /// does nothing.
    fn heard(&self, _heard: Heard) {}

    /// Returns `true` if senders can queue the next media. If it is `false`,
    /// the receiver refuses such requests.
    fn queues(&self) -> bool {
        true
    }

    /// Returns `true` if the receiver answers messages. A test returns `false`
    /// to imitate a device that hangs.
    fn answers(&self) -> bool {
        true
    }

    /// Runs after a request is done and before its answer is sent. The answer
    /// waits until this method returns.
    fn deliver(&self) {}

    /// Returns `true` if a launched application is not ready yet. The receiver
    /// calls this method before it sends a status.
    fn starting(&self) -> bool {
        false
    }
}

/// The app running, and what's loaded in it.
#[derive(Default)]
struct Running {
    app: Option<App>,
    /// How many it launched, and how many were loaded, ever.
    launched: u64,
    media_sessions: u64,
    loaded: Option<Playing>,
    /// What it goes on to once what's loaded ends, in order; and how many
    /// items it had, ever.
    queue: VecDeque<Queued>,
    items: u64,
}

impl Running {
    /// The next item's id.
    fn number_item(&mut self) -> u64 {
        self.items += 1;
        self.items
    }

    /// The status of what's loaded, if anything is, doing what `playback`
    /// says.
    fn status(&self, playback: Playback) -> Option<Value> {
        let playing = self.loaded.as_ref()?;
        let mut status = playing.status(playback);
        status["currentItemId"] = playing.item.into();
        status["items"] = iter::once(json!({"itemId": playing.item, "media": playing.said}))
            .chain((self.queue.iter()).map(|it| json!({"itemId": it.item, "media": it.said})))
            .collect();
        if playback.state == PlayerState::Idle(Some(IdleReason::Finished))
            && let Some(next) = self.queue.front()
        {
            status["loadingItemId"] = next.item.into();
        }
        Some(status)
    }

    /// Put the items a QUEUE_INSERT gives in the queue, before the one it
    /// names or at its end: false where one can't be, and then none is.
    fn insert(&mut self, asked: &Value) -> bool {
        let at = match asked["insertBefore"].as_u64() {
            Some(before) => self.queue.iter().position(|queued| queued.item == before),
            None => Some(self.queue.len()),
        };
        let items = (asked["items"].as_array()).filter(|items| !items.is_empty());
        let (Some(at), Some(items)) = (at, items) else {
            return false;
        };
        let Some(read) = items.iter().map(Queued::read).collect::<Option<Vec<_>>>() else {
            return false;
        };
        for (after, mut queued) in read.into_iter().enumerate() {
            queued.item = self.number_item();
            self.queue.insert(at + after, queued);
        }
        true
    }

    /// Take the items a QUEUE_REMOVE names out of the queue: false where it
    /// names none.
    fn remove(&mut self, asked: &Value) -> bool {
        let Some(ids) = asked["itemIds"].as_array() else {
            return false;
        };
        (self.queue).retain(|queued| !ids.contains(&queued.item.into()));
        true
    }
}

/// An item it's to play once what's before it ends.
struct Queued {
    item: u64,
    media: Media,
    /// The media as it was given.
    said: Value,
    start: f64,
    autoplay: bool,
    active_tracks: Vec<u32>,
}

impl Queued {
    /// An item as a sender gives it, not numbered yet: none if it says what
    /// its id is, which is the receiver's to say, or not where its media is.
    fn read(item: &Value) -> Option<Self> {
        if !item["itemId"].is_null() {
            return None;
        }
        Some(Self {
            item: 0,
            media: Media::read(&item["media"])?,
            said: item["media"].clone(),
            start: item["startTime"].as_f64().unwrap_or(0.0).max(0.0),
            autoplay: item["autoplay"].as_bool().unwrap_or(true),
            active_tracks: tracks(&item["activeTrackIds"]),
        })
    }
}

/// What's loaded, and how it's shown.
struct Playing {
    media_session: u64,
    item: u64,
    said: Value,
    active_tracks: Vec<u32>,
    volume: Volume,
}

/// A sender's connection.
struct Sender {
    id: u64,
    outgoing: Outgoing,
    /// Who on its end is connected to what on ours: the platform, or the
    /// app.
    links: Mutex<Vec<(String, String)>>,
    /// When it last said anything, by the clock.
    heard: Mutex<Instant>,
    /// The last it was told of what's loaded, but for where that was.
    told: Mutex<Value>,
}

impl Sender {
    fn is_linked(&self, to: &str) -> bool {
        lock(&self.links).iter().any(|(_, ours)| ours == to)
    }

    fn say(&self, from: &str, to: &str, namespace: &str, payload: &Value) {
        let sent = (self.outgoing).send(&CastMessage::json(from, to, namespace, payload));
        if let Err(err) = sent {
            log::debug!("chromecast receiver: to sender {}: {err}", self.id);
        }
    }

    /// Say `payload`, a media status, if `needed` or if it says something
    /// else than it was last told: where it is isn't.
    fn say_media(&self, from: &str, to: &str, payload: &Value, needed: bool) {
        let mut said = payload["status"][0].clone();
        if let Some(position) = said.get_mut("currentTime") {
            position.take();
        }
        // Held as it's sent, so what's kept is the last sent.
        let mut told = lock(&self.told);
        if needed || *told != said {
            self.say(from, to, MEDIA, payload);
            *told = said;
        }
    }
}

/// What the thread that tells senders is sent.
enum Tell {
    /// What's loaded may do something else now: tell each sender that
    /// wasn't told so; and all but the one `by` which it did.
    Changed { by: Option<u64> },
    /// The app at a transport closed, which every sender is told but the
    /// one that closed it.
    Closed { transport: String, by: Option<u64> },
    /// Say `payload` to every sender connected to `from`, but the one given.
    Say {
        from: String,
        namespace: &'static str,
        payload: Value,
        but: Option<u64>,
    },
    /// Say so once what's before it is told.
    #[cfg(any(test, feature = "fake"))]
    Told(std::sync::mpsc::Sender<()>),
    /// Nothing more: it's stopped.
    Stop,
}

struct Shared {
    config: Config,
    /// Where it takes senders.
    address: SocketAddr,
    tls: Arc<ServerConfig>,
    owner: Arc<dyn Owner>,
    running: Mutex<Running>,
    senders: Mutex<Vec<Arc<Sender>>>,
    connected: AtomicU64,
    telling: clock::Sender<Tell>,
    /// Set as it stops, for its threads to end.
    stopping: AtomicBool,
}

/// What a command is answered with, and what else comes of it.
struct Answer {
    payload: Value,
    /// Said to every sender after it.
    then: Option<Value>,
    /// Whether what's loaded does something else for it.
    changed: bool,
}

impl Answer {
    fn says(payload: Value) -> Self {
        Self {
            payload,
            then: None,
            changed: false,
        }
    }

    fn done(payload: Value) -> Self {
        Self {
            changed: true,
            ..Self::says(payload)
        }
    }

    fn refused(request: &Value, why: &str) -> Self {
        Self::says(json!({"type": "INVALID_REQUEST", "requestId": request, "reason": why}))
    }
}

/// `volume`, changed as SET_VOLUME asks: none if it asks nothing of it.
fn set_volume(asked: &Value, volume: Volume) -> Option<Volume> {
    let level = asked["level"].as_f64();
    let muted = asked["muted"].as_bool();
    if level.is_none() && muted.is_none() {
        return None;
    }
    Some(Volume {
        level: level.map_or(volume.level, |level| level.clamp(0.0, 1.0) as f32),
        muted: muted.unwrap_or(volume.muted),
    })
}

fn volume_json(volume: Volume) -> Value {
    // As it was asked for, not as the nearest f64 to it.
    let level: f64 = volume.level.to_string().parse().unwrap_or_default();
    json!({"level": level, "muted": volume.muted})
}

/// The tracks `ids` lists.
fn tracks(ids: &Value) -> Vec<u32> {
    ids.as_array()
        .into_iter()
        .flatten()
        .filter_map(|id| u32::try_from(id.as_u64()?).ok())
        .collect()
}

impl Playing {
    /// Its status, doing what `playback` says.
    fn status(&self, playback: Playback) -> Value {
        let (state, why) = playback.state.names();
        let mut media = self.said.clone();
        if let Some(duration) = playback.duration {
            media["duration"] = duration.into();
        }
        let mut status = json!({
            "mediaSessionId": self.media_session,
            "playbackRate": 1,
            "playerState": state,
            "currentTime": playback.position,
            "activeTrackIds": self.active_tracks,
            "media": media,
            "volume": volume_json(self.volume),
        });
        if let Some(why) = why {
            status["idleReason"] = why.into();
        }
        status
    }
}

fn media_status(request: &Value, status: Option<Value>) -> Value {
    let status: Vec<Value> = status.into_iter().collect();
    json!({"type": "MEDIA_STATUS", "requestId": request, "status": status})
}

impl Shared {
    fn stopping(&self) -> bool {
        self.stopping.load(Ordering::Relaxed)
    }

    /// Have the telling thread do `tell`, while there's one.
    fn have_told(&self, tell: Tell) {
        let _ = self.telling.send(tell);
    }

    fn receiver_status(&self, request: &Value) -> Value {
        let app = lock(&self.running).app.clone();
        let applications: Vec<Value> = app
            .iter()
            .map(|app| {
                let transport = match self.owner.starting() {
                    true => Value::Null,
                    false => app.transport.as_str().into(),
                };
                json!({
                    "appId": DEFAULT_MEDIA_RECEIVER,
                    "displayName": "Default Media Receiver",
                    "sessionId": app.session,
                    "transportId": transport,
                    "namespaces": [{"name": MEDIA}],
                    "statusText": "Ready To Cast",
                })
            })
            .collect();
        let mut volume = volume_json(self.owner.volume());
        volume["controlType"] = "attenuation".into();
        volume["stepInterval"] = 0.05.into();
        json!({
            "type": "RECEIVER_STATUS",
            "requestId": request,
            "status": {"applications": applications, "volume": volume},
        })
    }

    /// Serve the sender on `tcp` till it's gone.
    fn serve(&self, tcp: TcpStream, at: SocketAddr) {
        let started = ServerConnection::new(Arc::clone(&self.tls))
            .map_err(io::Error::other)
            .and_then(|tls| Channel::start(tcp, tls.into(), &Clock::system()));
        let (outgoing, channel) = match started {
            Ok(started) => started,
            Err(err) => {
                log::debug!("chromecast receiver: from {at}: {err}");
                return;
            }
        };
        let sender = Arc::new(Sender {
            id: self.connected.fetch_add(1, Ordering::Relaxed),
            outgoing,
            links: Mutex::default(),
            heard: Mutex::new(self.config.clock.now()),
            told: Mutex::default(),
        });
        lock(&self.senders).push(Arc::clone(&sender));
        self.owner.heard(Heard::Connected {
            id: sender.id,
            at: at.ip(),
        });
        // Closed as it stops, which ends the reading.
        if self.stopping() {
            sender.outgoing.close();
        }
        self.read(&sender, channel);
        lock(&self.senders).retain(|it| it.id != sender.id);
        self.owner.heard(Heard::Gone { id: sender.id });
    }

    /// Take what `sender` says till it's gone.
    fn read(&self, sender: &Sender, mut channel: Channel) {
        loop {
            match channel.next(None) {
                Ok(Came::Message(message)) => {
                    *lock(&sender.heard) = self.config.clock.now();
                    self.take(sender, &message);
                }
                Ok(Came::Late | Came::Closed) => return,
                Err(err) if err.kind() == io::ErrorKind::InvalidData => {
                    log::info!("chromecast receiver: not a message: {err}");
                }
                Err(err) => {
                    log::debug!("chromecast receiver: from sender {}: {err}", sender.id);
                    return;
                }
            }
        }
    }

    /// Do what `message` asks, and answer it.
    fn take(&self, sender: &Sender, message: &CastMessage) {
        if message.namespace == DEVICE_AUTH {
            return self.prove(sender, message);
        }
        let payload = message.payload();
        let (from, to) = (message.source_id.as_str(), message.destination_id.as_str());
        let namespace = message.namespace.as_str();
        self.owner.heard(Heard::Message(Received {
            namespace: namespace.to_owned(),
            source: from.to_owned(),
            destination: to.to_owned(),
            payload: payload.clone(),
        }));
        if !self.owner.answers() {
            return;
        }
        let reply = |namespace: &str, payload: &Value| {
            self.owner.deliver();
            sender.say(to, from, namespace, payload);
        };
        match (namespace, kind(&payload)) {
            (HEARTBEAT, "PING") => reply(HEARTBEAT, &json!({"type": "PONG"})),
            (CONNECTION, "CONNECT") => {
                let there = to == PLATFORM
                    || (lock(&self.running).app.as_ref()).is_some_and(|app| app.transport == to);
                if !there {
                    return reply(CONNECTION, &json!({"type": "CLOSE"}));
                }
                let link = (from.to_owned(), to.to_owned());
                let mut links = lock(&sender.links);
                if !links.contains(&link) {
                    links.push(link);
                }
                drop(links);
                // As devices do, and every so often from then on.
                if to == PLATFORM {
                    reply(HEARTBEAT, &json!({"type": "PING"}));
                }
            }
            (CONNECTION, "CLOSE") => {
                lock(&sender.links).retain(|(theirs, ours)| theirs != from || ours != to);
            }
            // What isn't connected to isn't heard.
            (RECEIVER | MEDIA, asked) if !sender.is_linked(to) => {
                log::info!("chromecast receiver: {asked} to {to}, which it isn't connected to");
            }
            (RECEIVER, asked) if to == PLATFORM => {
                if let Some(answer) = self.platform(sender, asked, &payload) {
                    reply(RECEIVER, &answer);
                }
            }
            (MEDIA, asked) if to != PLATFORM => {
                let Some(answer) = self.app(to, asked, &payload) else {
                    return;
                };
                if kind(&answer.payload) != "MEDIA_STATUS" {
                    log::info!("chromecast receiver: refused {asked}: {}", answer.payload);
                    return reply(MEDIA, &answer.payload);
                }
                self.owner.deliver();
                sender.say_media(to, from, &answer.payload, true);
                if let Some(then) = &answer.then {
                    sender.say(to, from, MEDIA, then);
                    self.have_told(Tell::Say {
                        from: to.to_owned(),
                        namespace: MEDIA,
                        payload: then.clone(),
                        but: Some(sender.id),
                    });
                }
                // It may do something else than it was answered by now.
                self.have_told(Tell::Changed {
                    by: answer.changed.then_some(sender.id),
                });
            }
            (_, asked) => log::debug!("chromecast receiver: {namespace} {asked:?}, not answered"),
        }
    }

    /// Prove which device it is, as `asked`, if it can.
    fn prove(&self, sender: &Sender, asked: &CastMessage) {
        let Config {
            certificate,
            identity,
            ..
        } = &self.config;
        if self.owner.answers()
            && let Some(answer) = identity::answer(asked, identity.as_ref(), certificate.der())
            && let Err(err) = sender.outgoing.send(&answer)
        {
            log::debug!("chromecast receiver: to sender {}: {err}", sender.id);
        }
    }

    /// What the platform answers `asked` of it; none to what it doesn't
    /// know.
    fn platform(&self, sender: &Sender, asked: &str, payload: &Value) -> Option<Value> {
        let request = &payload["requestId"];
        let changed = match asked {
            "GET_STATUS" => false,
            "LAUNCH" => {
                if payload["appId"] != DEFAULT_MEDIA_RECEIVER {
                    return Some(json!({
                        "type": "LAUNCH_ERROR",
                        "requestId": request,
                        "reason": "NOT_FOUND",
                    }));
                }
                self.launch()
            }
            "STOP" => {
                let ours = (lock(&self.running).app.as_ref())
                    .is_some_and(|app| Some(app.session.as_str()) == payload["sessionId"].as_str());
                if ours && let Some(app) = self.end_app() {
                    self.have_told(Tell::Closed {
                        transport: app.transport,
                        by: Some(sender.id),
                    });
                }
                ours
            }
            "SET_VOLUME" => match set_volume(&payload["volume"], self.owner.volume()) {
                Some(volume) => self.owner.told(Told::Volume(volume)).is_ok(),
                None => return Some(Answer::refused(request, "INVALID_PARAMS").payload),
            },
            _ => return None,
        };
        let status = self.receiver_status(request);
        if changed {
            let mut payload = status.clone();
            payload["requestId"] = 0.into();
            self.have_told(Tell::Say {
                from: PLATFORM.into(),
                namespace: RECEIVER,
                payload,
                but: Some(sender.id),
            });
        }
        Some(status)
    }

    /// Launch the app, unless it runs: whether it wasn't running.
    fn launch(&self) -> bool {
        let app = {
            let mut running = lock(&self.running);
            if running.app.is_some() {
                return false;
            }
            running.launched += 1;
            let app = App {
                session: format!("session-{}", running.launched),
                transport: format!("transport-{}", running.launched),
            };
            running.app = Some(app.clone());
            app
        };
        self.owner.heard(Heard::Launched(app));
        true
    }

    /// End the app, and stop what plays in it: the app that ran, if one
    /// did. Nobody's told.
    fn end_app(&self) -> Option<App> {
        let app = {
            let mut running = lock(&self.running);
            let app = running.app.take()?;
            if running.loaded.take().is_some() {
                let _ = self.owner.told(Told::Stop);
            }
            app
        };
        self.owner.heard(Heard::Closed);
        Some(app)
    }

    /// What the app at `transport` answers `asked` of it; none to what's no
    /// command, or once it's closed.
    fn app(&self, transport: &str, asked: &str, payload: &Value) -> Option<Answer> {
        let request = &payload["requestId"];
        let refused = |why: &str| Some(Answer::refused(request, why));
        let mut running = lock(&self.running);
        let runs = (running.app.as_ref()).is_some_and(|app| app.transport == transport);
        if asked.is_empty() || !runs {
            return None;
        }
        if asked == "LOAD" {
            return Some(self.load(&mut running, payload));
        }
        let id = payload["mediaSessionId"].as_u64();
        let running = &mut *running;
        let Some(playing) = &mut running.loaded else {
            return match asked {
                "GET_STATUS" => Some(Answer::says(media_status(request, None))),
                _ => refused("INVALID_MEDIA_SESSION_ID"),
            };
        };
        if id.is_some_and(|id| id != playing.media_session)
            || (id.is_none() && asked != "GET_STATUS")
        {
            return refused("INVALID_MEDIA_SESSION_ID");
        }
        let done = match asked {
            "GET_STATUS" => {
                let status = running.status(self.owner.playback());
                return Some(Answer::says(media_status(request, status)));
            }
            "PLAY" => self.owner.told(Told::Play),
            "PAUSE" => self.owner.told(Told::Pause),
            "SEEK" => {
                let Some(to) = payload["currentTime"].as_f64() else {
                    return refused("INVALID_PARAMS");
                };
                let sought = self.owner.told(Told::Seek(to.max(0.0)));
                sought.and_then(|()| match payload["resumeState"].as_str() {
                    Some("PLAYBACK_START") => self.owner.told(Told::Play),
                    Some("PLAYBACK_PAUSE") => self.owner.told(Told::Pause),
                    _ => Ok(()),
                })
            }
            "STOP" => {
                let stopped = Playback {
                    state: PlayerState::Idle(Some(IdleReason::Cancelled)),
                    ..self.owner.playback()
                };
                let _ = self.owner.told(Told::Stop);
                let status = playing.status(stopped);
                running.loaded = None;
                return Some(Answer {
                    then: Some(media_status(&0.into(), Some(status.clone()))),
                    ..Answer::says(media_status(request, Some(status)))
                });
            }
            "EDIT_TRACKS_INFO" => {
                let active = match payload.get("activeTrackIds") {
                    Some(ids) => tracks(ids),
                    None => playing.active_tracks.clone(),
                };
                let style = payload.get("textTrackStyle").cloned();
                let told = Told::Tracks {
                    active: active.clone(),
                    style: style.clone(),
                };
                self.owner.told(told).map(|()| {
                    playing.active_tracks = active;
                    if let Some(style) = style {
                        playing.said["textTrackStyle"] = style;
                    }
                })
            }
            "SET_VOLUME" => {
                let Some(volume) = set_volume(&payload["volume"], playing.volume) else {
                    return refused("INVALID_PARAMS");
                };
                (self.owner.told(Told::StreamVolume(volume))).map(|()| playing.volume = volume)
            }
            "QUEUE_INSERT" | "QUEUE_REMOVE" if !self.owner.queues() => Err(Refused),
            "QUEUE_INSERT" if running.insert(payload) => Ok(()),
            "QUEUE_REMOVE" if running.remove(payload) => Ok(()),
            "QUEUE_INSERT" | "QUEUE_REMOVE" => return refused("INVALID_PARAMS"),
            _ => return refused("INVALID_COMMAND"),
        };
        Some(match done {
            Ok(()) => {
                let status = running.status(self.owner.playback());
                Answer::done(media_status(request, status))
            }
            Err(Refused) => {
                Answer::says(json!({"type": "INVALID_PLAYER_STATE", "requestId": request}))
            }
        })
    }

    /// Load what LOAD's `payload` says in place of what's loaded, which is
    /// then said to have been interrupted.
    fn load(&self, running: &mut Running, payload: &Value) -> Answer {
        let request = &payload["requestId"];
        let said = payload["media"].clone();
        let Some(media) = Media::read(&said) else {
            return Answer::refused(request, "INVALID_PARAMS");
        };
        let media_session = running.media_sessions + 1;
        let active_tracks = tracks(&payload["activeTrackIds"]);
        let before = self.owner.playback();
        let loaded = Loaded {
            media_session,
            media,
            said: said.clone(),
            start: payload["currentTime"].as_f64().unwrap_or(0.0).max(0.0),
            autoplay: payload["autoplay"].as_bool().unwrap_or(true),
            active_tracks: active_tracks.clone(),
        };
        if self.owner.told(Told::Load(Box::new(loaded))).is_err() {
            return Answer::says(json!({"type": "LOAD_FAILED", "requestId": request}));
        }
        running.media_sessions = media_session;
        running.queue.clear();
        let playing = Playing {
            media_session,
            item: running.number_item(),
            said,
            active_tracks,
            volume: Volume {
                level: 1.0,
                muted: false,
            },
        };
        let interrupted = running.loaded.replace(playing).map(|old| {
            let interrupted = Playback {
                state: PlayerState::Idle(Some(IdleReason::Interrupted)),
                ..before
            };
            media_status(&0.into(), Some(old.status(interrupted)))
        });
        Answer {
            then: interrupted,
            ..Answer::done(media_status(request, running.status(self.owner.playback())))
        }
    }

    /// Go on to the first of what's queued: whether there was one, and its
    /// owner took it.
    fn go_on(&self, running: &mut Running) -> bool {
        let Some(playing) = &mut running.loaded else {
            return false;
        };
        let Some(next) = running.queue.pop_front() else {
            return false;
        };
        let loaded = Loaded {
            media_session: playing.media_session,
            media: next.media,
            said: next.said.clone(),
            start: next.start,
            autoplay: next.autoplay,
            active_tracks: next.active_tracks.clone(),
        };
        if self.owner.told(Told::Load(Box::new(loaded))).is_err() {
            return false;
        }
        playing.item = next.item;
        playing.said = next.said;
        playing.active_tracks = next.active_tracks;
        true
    }

    /// The senders connected to `to`.
    fn linked(&self, to: &str) -> Vec<Arc<Sender>> {
        lock(&self.senders)
            .iter()
            .filter(|sender| sender.is_linked(to))
            .cloned()
            .collect()
    }

    /// Say `payload` to every sender connected to `from`, but the one
    /// given.
    fn say(&self, from: &str, namespace: &str, payload: &Value, but: Option<u64>) {
        for sender in self.linked(from) {
            if Some(sender.id) != but {
                sender.say(from, EVERYONE, namespace, payload);
            }
        }
    }

    /// Tell each sender what's loaded does now, unless it was told so; and
    /// all but the one `by` which it does.
    fn tell_changed(&self, by: Option<u64>) {
        let transport = (lock(&self.running).app.as_ref()).map(|app| app.transport.clone());
        let Some(transport) = transport else {
            return;
        };
        for sender in self.linked(&transport) {
            let status = lock(&self.running).status(self.owner.playback());
            let Some(status) = status else {
                return;
            };
            let status = media_status(&0.into(), Some(status));
            let needed = by.is_some_and(|by| by != sender.id);
            sender.say_media(&transport, EVERYONE, &status, needed);
        }
    }

    /// Have `change` change what's loaded, or what its owner does with it,
    /// and senders told in the same step: what one asks is done before or
    /// after, not between them, where it could undo the change unsaid.
    #[cfg(any(test, feature = "fake"))]
    fn change_and_tell<T>(&self, change: impl FnOnce(&mut Running) -> T) -> T {
        let mut running = lock(&self.running);
        let changed = change(&mut running);
        let app = running.app.as_ref().map(|app| app.transport.clone());
        if let Some((transport, status)) = app.zip(running.status(self.owner.playback())) {
            let status = media_status(&0.into(), Some(status));
            for sender in self.linked(&transport) {
                sender.say_media(&transport, EVERYONE, &status, false);
            }
        }
        changed
    }

    /// Tell every sender connected to the app at `transport` that it
    /// closed, but the one `by` which it did.
    fn tell_closed(&self, transport: &str, by: Option<u64>) {
        let close = json!({"type": "CLOSE"});
        for sender in self.linked(transport) {
            if Some(sender.id) != by {
                sender.say(transport, EVERYONE, CONNECTION, &close);
            }
            lock(&sender.links).retain(|(_, ours)| ours != transport);
        }
    }

    /// Ping every sender, and close the connections of those silent for
    /// too long.
    fn beat(&self) {
        let now = self.config.clock.now();
        let senders = lock(&self.senders).clone();
        for sender in senders {
            if now >= *lock(&sender.heard) + SILENCE {
                log::info!(
                    "chromecast receiver: sender {} stopped answering",
                    sender.id
                );
                sender.outgoing.close();
            } else {
                sender.say(PLATFORM, EVERYONE, HEARTBEAT, &json!({"type": "PING"}));
            }
        }
    }

    /// Tell senders what they're to be told, and ping them, till it's
    /// stopped.
    fn tell(&self, telling: &clock::Receiver<Tell>) {
        let mut beat = self.config.clock.now() + HEARTBEAT_EVERY;
        loop {
            let now = self.config.clock.now();
            match telling.recv_within_from(now, beat.saturating_duration_since(now)) {
                Ok(Tell::Changed { by }) => self.tell_changed(by),
                Ok(Tell::Closed { transport, by }) => self.tell_closed(&transport, by),
                Ok(Tell::Say {
                    from,
                    namespace,
                    payload,
                    but,
                }) => self.say(&from, namespace, &payload, but),
                #[cfg(any(test, feature = "fake"))]
                Ok(Tell::Told(told)) => {
                    let _ = told.send(());
                }
                Ok(Tell::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => {
                    beat = self.config.clock.now() + HEARTBEAT_EVERY;
                    self.beat();
                }
            }
        }
    }
}

/// A Cast device that accepts senders until it is dropped.
pub struct Receiver {
    shared: Arc<Shared>,
    accepting: Mutex<Option<JoinHandle<()>>>,
}

impl Receiver {
    /// Starts to accept senders, and sends their commands to `owner`.
    ///
    /// Senders cannot find the receiver yet. Announce the
    /// [`service`](Self::service) with [`network::mdns`] for that.
    ///
    /// # Errors
    ///
    /// Returns an error if the address cannot be used, or if a thread cannot
    /// start.
    pub fn start(config: Config, owner: Arc<dyn Owner>) -> io::Result<Self> {
        let tls = config.certificate.config()?;
        let listener = TcpListener::bind(config.address)?;
        let address = listener.local_addr()?;
        let (telling, tells) = clock::channel(&config.clock);
        let shared = Arc::new(Shared {
            config,
            address,
            tls,
            owner,
            running: Mutex::default(),
            senders: Mutex::default(),
            connected: AtomicU64::new(1),
            telling,
            stopping: AtomicBool::new(false),
        });
        let sharing = Arc::clone(&shared);
        thread::Builder::new()
            .name("chromecast tell".into())
            .spawn(move || sharing.tell(&tells))?;
        let taking = Arc::clone(&shared);
        let accepting = thread::Builder::new()
            .name("chromecast receiver".into())
            .spawn(move || accept(&taking, &listener))?;
        Ok(Self {
            shared,
            accepting: Mutex::new(Some(accepting)),
        })
    }

    /// Returns the address of the receiver, with the port that is in use.
    pub fn address(&self) -> SocketAddr {
        self.shared.address
    }

    /// Returns the id of the receiver.
    pub fn id(&self) -> &str {
        &self.shared.config.id
    }

    /// Returns the mDNS service that announces the receiver under this `name`.
    pub fn service(&self, name: &str) -> Service {
        let Config {
            id,
            model,
            capabilities,
            ..
        } = &self.shared.config;
        let txt = [
            ("id", id.as_str()),
            ("ve", "05"),
            ("md", model),
            ("fn", name),
            ("ca", &capabilities.0.to_string()),
            ("st", "0"),
            ("rs", ""),
        ];
        Service {
            kind: SERVICE.to_owned(),
            instance: format!("{}-{id}", model.replace(' ', "-")),
            port: self.shared.address.port(),
            txt: txt
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
        }
    }

    /// Sends the state of the [`Owner`] to all senders, if it changed.
    pub fn changed(&self) {
        self.shared.have_told(Tell::Changed { by: None });
    }

    /// Loads the next media from the queue, because the current media ended.
    ///
    /// Returns `false` if the queue is empty, or if the [`Owner`] refuses the
    /// media. Do not call this method while you hold a lock of the owner.
    pub fn go_on(&self) -> bool {
        let went_on = self.shared.go_on(&mut lock(&self.shared.running));
        if went_on {
            self.changed();
        }
        went_on
    }

    /// Wait till senders are told all they're to be so far.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn told(&self) {
        let (told, all_told) = std::sync::mpsc::channel();
        self.shared.have_told(Tell::Told(told));
        // Stopped, it tells no one.
        let _ = all_told.recv();
    }

    /// Have `change` change what its owner does with what's loaded, by
    /// itself, and senders told in the same step: back once they were.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn change_and_tell(&self, change: impl FnOnce()) {
        self.shared.change_and_tell(|_| change());
        self.told();
    }

    /// As `go_on`, in a media session of its own if `anew`, and senders told
    /// in the same step: back once they were.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn go_on_and_tell(&self, anew: bool) -> bool {
        let went_on = self.shared.change_and_tell(|running| {
            if anew && let Some(loaded) = &mut running.loaded {
                running.media_sessions += 1;
                loaded.media_session = running.media_sessions;
            }
            self.shared.go_on(running)
        });
        self.told();
        went_on
    }

    /// Say `payload` to every sender connected to `from`.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn say(&self, from: &str, namespace: &str, payload: &Value) {
        self.shared.say(from, namespace, payload, None);
    }

    /// Close the app, as a remote's home button does, and tell senders if
    /// `told`.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn close_app(&self, told: bool) {
        if let Some(app) = self.shared.end_app()
            && told
        {
            self.shared.have_told(Tell::Closed {
                transport: app.transport,
                by: None,
            });
        }
    }

    /// Its status.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn status(&self) -> Value {
        self.shared.receiver_status(&0.into())
    }

    /// Load `media`, as another sender has it do, and senders told in the
    /// same step: back once they were.
    #[cfg(any(test, feature = "fake"))]
    pub(crate) fn load(&self, media: Value) {
        let payload = json!({"type": "LOAD", "media": media});
        let load = |running: &mut Running| self.shared.load(running, &payload);
        let answer = self.shared.change_and_tell(load);
        assert_eq!(kind(&answer.payload), "MEDIA_STATUS");
        self.told();
    }

    /// Removes the receiver from the network. All connections and the listener
    /// are closed when this function returns.
    pub fn stop(&self) {
        if self.shared.stopping.swap(true, Ordering::Relaxed) {
            return;
        }
        let senders = lock(&self.shared.senders).clone();
        for sender in senders {
            sender.outgoing.close();
        }
        // Each of its threads waits for what comes next: a connection, and
        // what to tell.
        let _ = TcpStream::connect(self.shared.address);
        self.shared.have_told(Tell::Stop);
        if let Some(accepting) = lock(&self.accepting).take() {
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
fn accept(shared: &Arc<Shared>, listener: &TcpListener) {
    loop {
        let taken = listener.accept();
        if shared.stopping() {
            return;
        }
        let (tcp, at) = match taken {
            Ok(taken) => taken,
            Err(err) => {
                log::debug!("chromecast receiver: {err}");
                continue;
            }
        };
        let serving = Arc::clone(shared);
        let served = thread::Builder::new()
            .name("chromecast sender".into())
            .spawn(move || serving.serve(tcp, at));
        if let Err(err) = served {
            log::warn!("chromecast receiver: can't serve {at}: {err}");
        }
    }
}

#[cfg(test)]
#[path = "tests/receiver.rs"]
mod tests;
