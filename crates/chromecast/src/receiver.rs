//! A Cast device that senders can cast to.
//!
//! A [`Receiver`] acts like a Chromecast. It accepts encrypted connections,
//! starts the Default Media Receiver, and handles the messages of senders. It
//! does not play media itself. Your implementation of [`Owner`] gets each
//! command, carries it out or refuses it, and reports what plays.
//!
//! The state of the receiver is a [`Core`], which contains your owner. You
//! hold the core behind a lock of your own, and implement [`Keeper`] so that
//! the threads of the receiver can reach it.

use std::collections::VecDeque;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::{io, iter};

use network::clock::Clock;
use network::listening::{Connections, Limits, Listening, Taken};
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
use crate::session::{Beat, DEFAULT_MEDIA_RECEIVER, Heartbeat};

/// Who a message to every sender is for.
const EVERYONE: &str = "*";
/// Senders connected at once.
const LIMITS: Limits = Limits {
    all: 32,
    from_one: 16,
};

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
/// at a time, while the [`Keeper`] holds the lock of the [`Core`]. Do not lock
/// the core in them, because this causes a deadlock.
pub trait Owner: Send + 'static {
    /// Carries out a command.
    ///
    /// # Errors
    ///
    /// Returns [`Refused`] if the command is not possible.
    fn told(&mut self, told: Told) -> Result<(), Refused>;

    /// Returns the current state of the loaded media.
    fn playback(&self) -> Playback;

    /// Returns the volume of the device.
    fn volume(&self) -> Volume;

    /// Gets a report about something that happened. The default implementation
    /// does nothing.
    fn heard(&mut self, _heard: Heard) {}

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

    /// Returns `true` if a launched application is not ready yet. The receiver
    /// calls this method before it sends a status.
    fn is_starting(&mut self) -> bool {
        false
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
    fn deliver(&self) {}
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
    links: Vec<(String, String)>,
    /// The last it was told of what's loaded, but for where that was.
    told: Value,
}

impl Sender {
    fn is_linked(&self, to: &str) -> bool {
        self.links.iter().any(|(_, ours)| ours == to)
    }

    fn say(&self, from: &str, to: &str, namespace: &str, payload: &Value) {
        let sent = (self.outgoing).send(&CastMessage::json(from, to, namespace, payload));
        if let Err(err) = sent {
            log::debug!("chromecast receiver: to sender {}: {err}", self.id);
        }
    }

    /// Say `payload`, a media status, if `needed` or if it says something
    /// else than it was last told: where it is isn't.
    fn say_media(&mut self, from: &str, to: &str, payload: &Value, needed: bool) {
        let mut said = payload["status"][0].clone();
        if let Some(position) = said.get_mut("currentTime") {
            position.take();
        }
        if needed || self.told != said {
            self.say(from, to, MEDIA, payload);
            self.told = said;
        }
    }
}

/// The state of a [`Receiver`]: what runs on it, what is loaded and queued,
/// and the senders that are connected.
///
/// You hold it, behind a lock that a [`Keeper`] opens for the threads of the
/// receiver. The receiver tells its senders each change while the lock is
/// held, so they learn of the changes in the order in which they happen.
pub struct Core<O> {
    /// Your part of the state, which carries out the commands of senders.
    ///
    /// After you change what it does by yourself, call
    /// [`changed`](Self::changed).
    pub owner: O,
    running: Running,
    senders: Vec<Sender>,
}

/// What a message is answered with: said as `from`, to `to`.
struct Reply {
    from: String,
    to: String,
    namespace: &'static str,
    answer: Answer,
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

    /// Whether it says what's loaded, not why it wasn't done.
    fn is_status(&self) -> bool {
        kind(&self.payload) == "MEDIA_STATUS"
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

impl<O: Owner> Core<O> {
    /// Creates the state of a receiver without an application and without
    /// senders.
    pub fn new(owner: O) -> Self {
        Self {
            owner,
            running: Running::default(),
            senders: Vec::new(),
        }
    }

    /// Sends the state of the [`Owner`] to all senders, if it changed.
    pub fn changed(&mut self) {
        self.tell_changed(None);
    }

    /// Loads the next media from the queue, because the current media ended,
    /// and tells all senders.
    ///
    /// Returns `false` if the queue is empty, or if the [`Owner`] refuses the
    /// media.
    pub fn go_on(&mut self) -> bool {
        let Some(playing) = &mut self.running.loaded else {
            return false;
        };
        let Some(next) = self.running.queue.pop_front() else {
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
        self.changed();
        true
    }

    fn receiver_status(&mut self, request: &Value) -> Value {
        let applications: Vec<Value> = (self.running.app.iter())
            .map(|app| {
                let transport = match self.owner.is_starting() {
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

    /// Take the sender numbered `id`, at `at`, which is told by `outgoing`.
    fn connected(&mut self, id: u64, at: IpAddr, outgoing: Outgoing) {
        self.senders.push(Sender {
            id,
            outgoing,
            links: Vec::new(),
            told: Value::Null,
        });
        self.owner.heard(Heard::Connected { id, at });
    }

    /// Let go of the sender numbered `id`, whose connection ended.
    fn gone(&mut self, id: u64) {
        self.senders.retain(|sender| sender.id != id);
        self.owner.heard(Heard::Gone { id });
    }

    fn sender(&mut self, id: u64) -> Option<&mut Sender> {
        self.senders.iter_mut().find(|sender| sender.id == id)
    }

    /// Do what `message` of the sender numbered `id` asks: the answer to
    /// it, to be sent with `reply`; none where it has none.
    fn receive(&mut self, id: u64, message: &CastMessage) -> Option<Reply> {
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
            return None;
        }
        let reply = |namespace, answer| {
            Some(Reply {
                from: to.to_owned(),
                to: from.to_owned(),
                namespace,
                answer,
            })
        };
        let says = |namespace, payload| reply(namespace, Answer::says(payload));
        match (namespace, kind(&payload)) {
            (HEARTBEAT, "PING") => says(HEARTBEAT, json!({"type": "PONG"})),
            (CONNECTION, "CONNECT") => {
                let there = to == PLATFORM
                    || (self.running.app.as_ref()).is_some_and(|app| app.transport == to);
                if !there {
                    return says(CONNECTION, json!({"type": "CLOSE"}));
                }
                let link = (from.to_owned(), to.to_owned());
                if let Some(sender) = self.sender(id)
                    && !sender.links.contains(&link)
                {
                    sender.links.push(link);
                }
                // As devices do, and every so often from then on.
                match to == PLATFORM {
                    true => says(HEARTBEAT, json!({"type": "PING"})),
                    false => None,
                }
            }
            (CONNECTION, "CLOSE") => {
                if let Some(sender) = self.sender(id) {
                    (sender.links).retain(|(theirs, ours)| theirs != from || ours != to);
                }
                None
            }
            // What isn't connected to isn't heard.
            (RECEIVER | MEDIA, asked) if !self.sender(id).is_some_and(|it| it.is_linked(to)) => {
                log::info!("chromecast receiver: {asked} to {to}, which it isn't connected to");
                None
            }
            (RECEIVER, asked) if to == PLATFORM => {
                says(RECEIVER, self.platform(id, asked, &payload)?)
            }
            (MEDIA, asked) if to != PLATFORM => {
                let answer = self.app(to, asked, &payload)?;
                if !answer.is_status() {
                    log::info!("chromecast receiver: refused {asked}: {}", answer.payload);
                }
                reply(MEDIA, answer)
            }
            (_, asked) => {
                log::debug!("chromecast receiver: {namespace} {asked:?}, not answered");
                None
            }
        }
    }

    /// Answer the sender numbered `id` with `reply`, and tell the others
    /// what came of what it asked.
    fn reply(&mut self, id: u64, reply: Reply) {
        let Reply {
            from,
            to,
            namespace,
            answer,
        } = reply;
        let is_status = answer.is_status();
        let Answer {
            payload,
            then,
            changed,
        } = answer;
        if let Some(sender) = self.sender(id) {
            match is_status {
                true => sender.say_media(&from, &to, &payload, true),
                false => sender.say(&from, &to, namespace, &payload),
            }
            if let Some(then) = &then {
                sender.say(&from, &to, MEDIA, then);
            }
        }
        if let Some(then) = &then {
            self.say(&from, MEDIA, then, Some(id));
        }
        if is_status {
            // It may do something else than it was answered by now.
            self.tell_changed(changed.then_some(id));
        }
    }

    /// What the platform answers `asked` of it by the sender numbered `id`,
    /// the others told what it changed; none to what it doesn't know.
    fn platform(&mut self, id: u64, asked: &str, payload: &Value) -> Option<Value> {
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
                let ours = (self.running.app.as_ref())
                    .is_some_and(|app| Some(app.session.as_str()) == payload["sessionId"].as_str());
                if ours && let Some(app) = self.end_app() {
                    self.tell_closed(&app.transport, Some(id));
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
            self.say(PLATFORM, RECEIVER, &payload, Some(id));
        }
        Some(status)
    }

    /// Launch the app, unless it runs: whether it wasn't running.
    fn launch(&mut self) -> bool {
        let running = &mut self.running;
        if running.app.is_some() {
            return false;
        }
        running.launched += 1;
        let app = App {
            session: format!("session-{}", running.launched),
            transport: format!("transport-{}", running.launched),
        };
        running.app = Some(app.clone());
        self.owner.heard(Heard::Launched(app));
        true
    }

    /// End the app, and stop what plays in it: the app that ran, if one
    /// did. Nobody's told.
    fn end_app(&mut self) -> Option<App> {
        let app = self.running.app.take()?;
        if self.running.loaded.take().is_some() {
            let _ = self.owner.told(Told::Stop);
        }
        self.owner.heard(Heard::Closed);
        Some(app)
    }

    /// What the app at `transport` answers `asked` of it; none to what's no
    /// command, or once it's closed.
    fn app(&mut self, transport: &str, asked: &str, payload: &Value) -> Option<Answer> {
        let request = &payload["requestId"];
        let refused = |why: &str| Some(Answer::refused(request, why));
        let runs = (self.running.app.as_ref()).is_some_and(|app| app.transport == transport);
        if asked.is_empty() || !runs {
            return None;
        }
        if asked == "LOAD" {
            return Some(self.load(payload));
        }
        let id = payload["mediaSessionId"].as_u64();
        let running = &mut self.running;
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
    fn load(&mut self, payload: &Value) -> Answer {
        let request = &payload["requestId"];
        let said = payload["media"].clone();
        let Some(media) = Media::read(&said) else {
            return Answer::refused(request, "INVALID_PARAMS");
        };
        let running = &mut self.running;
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

    /// Say `payload` to every sender connected to `from`, but the one
    /// given.
    fn say(&self, from: &str, namespace: &str, payload: &Value, but: Option<u64>) {
        for sender in &self.senders {
            if sender.is_linked(from) && Some(sender.id) != but {
                sender.say(from, EVERYONE, namespace, payload);
            }
        }
    }

    /// Tell each sender what's loaded does now, unless it was told so; and
    /// all but the one `by` which it does.
    fn tell_changed(&mut self, by: Option<u64>) {
        let Some(app) = &self.running.app else {
            return;
        };
        let Some(status) = self.running.status(self.owner.playback()) else {
            return;
        };
        let status = media_status(&0.into(), Some(status));
        for sender in &mut self.senders {
            if sender.is_linked(&app.transport) {
                let needed = by.is_some_and(|by| by != sender.id);
                sender.say_media(&app.transport, EVERYONE, &status, needed);
            }
        }
    }

    /// Tell every sender connected to the app at `transport` that it
    /// closed, but the one `by` which it did.
    fn tell_closed(&mut self, transport: &str, by: Option<u64>) {
        self.say(transport, CONNECTION, &json!({"type": "CLOSE"}), by);
        for sender in &mut self.senders {
            sender.links.retain(|(_, ours)| ours != transport);
        }
    }
}

/// What a fake does by itself.
#[cfg(any(test, feature = "fake"))]
impl<O: Owner> Core<O> {
    /// As `go_on`, in a media session of its own.
    pub(crate) fn go_on_anew(&mut self) -> bool {
        if let Some(loaded) = &mut self.running.loaded {
            self.running.media_sessions += 1;
            loaded.media_session = self.running.media_sessions;
        }
        self.go_on()
    }

    /// Say `payload` to every sender connected to `from`.
    pub(crate) fn say_to_all(&self, from: &str, namespace: &str, payload: &Value) {
        self.say(from, namespace, payload, None);
    }

    /// Close the app, as a remote's home button does, and tell senders if
    /// `told`.
    pub(crate) fn close_app(&mut self, told: bool) {
        if let Some(app) = self.end_app()
            && told
        {
            self.tell_closed(&app.transport, None);
        }
    }

    /// Its status.
    pub(crate) fn status(&mut self) -> Value {
        self.receiver_status(&0.into())
    }

    /// Load `media`, as another sender has it do, and tell senders.
    pub(crate) fn load_media(&mut self, media: Value) {
        let answer = self.load(&json!({"type": "LOAD", "media": media}));
        assert!(answer.is_status());
        self.changed();
    }
}

/// Serve the sender on the connection `taken` till it's gone.
fn serve<K: Keeper>(
    taken: &Taken,
    keeper: &K,
    config: &Config,
    tls: &Arc<ServerConfig>,
) -> io::Result<()> {
    let id = taken.number();
    let tls = ServerConnection::new(Arc::clone(tls)).map_err(io::Error::other)?;
    let tcp = taken.stream.try_clone()?;
    let (outgoing, channel) = Channel::start(tcp, tls.into(), &config.clock)?;
    keeper.with(|core| core.connected(id, taken.from, outgoing.clone()));
    let read = read(id, channel, &outgoing, keeper, config);
    keeper.with(|core| core.gone(id));
    read
}

/// Take what the sender numbered `id` says over `channel`, and ping it, till
/// it's gone, or silent for too long.
fn read<K: Keeper>(
    id: u64,
    mut channel: Channel,
    outgoing: &Outgoing,
    keeper: &K,
    config: &Config,
) -> io::Result<()> {
    let clock = channel.clock().clone();
    let mut heartbeat = Heartbeat::new(clock.now());
    loop {
        match heartbeat.beat(clock.now()) {
            Beat::Silent => {
                log::info!("chromecast receiver: sender {id} stopped answering");
                channel.close();
                return Ok(());
            }
            Beat::Ping => {
                let ping = json!({"type": "PING"});
                outgoing.send(&CastMessage::json(PLATFORM, EVERYONE, HEARTBEAT, &ping))?;
            }
            Beat::None => {}
        }
        match channel.next(Some(heartbeat.until())) {
            Ok(Came::Message(message)) => {
                heartbeat.heard(clock.now());
                if message.namespace == DEVICE_AUTH {
                    if keeper.with(|core| core.owner.answers()) {
                        prove(&message, config, outgoing)?;
                    }
                } else if let Some(reply) = keeper.with(|core| core.receive(id, &message)) {
                    keeper.deliver();
                    keeper.with(|core| core.reply(id, reply));
                }
            }
            Ok(Came::Late) => {}
            Ok(Came::Closed) => return Ok(()),
            Err(err) if err.kind() == io::ErrorKind::InvalidData => {
                log::info!("chromecast receiver: not a message: {err}");
            }
            Err(err) => return Err(err),
        }
    }
}

/// Prove which device it is, as `asked`, if it can.
fn prove(asked: &CastMessage, config: &Config, outgoing: &Outgoing) -> io::Result<()> {
    let Config {
        certificate,
        identity,
        ..
    } = config;
    match identity::answer(asked, identity.as_ref(), certificate.der()) {
        Some(answer) => outgoing.send(&answer),
        None => Ok(()),
    }
}

/// A Cast device that accepts senders until it is dropped.
///
/// When you drop it, it leaves the network. All connections and the listener
/// are closed after the drop. The [`Core`] stays with you.
pub struct Receiver {
    config: Arc<Config>,
    listening: Listening,
}

impl Receiver {
    /// Starts to accept senders, and reaches the state of the receiver with
    /// `keeper`.
    ///
    /// Senders cannot find the receiver yet. Announce the
    /// [`service`](Self::service) with [`network::mdns`] for that.
    ///
    /// # Errors
    ///
    /// Returns an error if the address cannot be used, or if a thread cannot
    /// start.
    pub fn start<K: Keeper>(config: Config, keeper: Arc<K>) -> io::Result<Self> {
        let tls = config.certificate.config()?;
        let config = Arc::new(config);
        let connections = (Connections::new(LIMITS), config.clock.clone());
        let serving = Arc::clone(&config);
        let serve = move |taken: Taken| {
            if let Err(err) = serve(&taken, &*keeper, &serving, &tls) {
                log::debug!("chromecast receiver: from {}: {err}", taken.from);
            }
        };
        let name = "chromecast receiver";
        let listening = Listening::start(config.address, name, connections, |_| true, serve)?;
        Ok(Self { config, listening })
    }

    /// Returns the address of the receiver, with the port that is in use.
    pub fn address(&self) -> SocketAddr {
        self.listening.address()
    }

    /// Returns the id of the receiver.
    pub fn id(&self) -> &str {
        &self.config.id
    }

    /// Returns the mDNS service that announces the receiver under this `name`.
    pub fn service(&self, name: &str) -> Service {
        let Config {
            id,
            model,
            capabilities,
            ..
        } = &*self.config;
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
            port: self.address().port(),
            txt: txt
                .iter()
                .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
                .collect(),
        }
    }
}

#[cfg(test)]
#[path = "tests/receiver.rs"]
mod tests;
