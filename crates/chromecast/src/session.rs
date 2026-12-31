//! A cast to a device.
//!
//! A session starts the Default Media Receiver on the device, then loads and
//! controls media. Each request waits for its answer. One thread has the
//! connection. It passes on what the device says, and sends a regular
//! heartbeat, so that both sides know that the connection works. The session
//! itself takes in what the device said, when its owner asks for the changes
//! or makes a request.

use std::collections::VecDeque;
use std::mem;
use std::pin::Pin;
use std::sync::mpsc::RecvTimeoutError;
use std::task::{Context, Poll, Waker, ready};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use futures_core::Stream;
use network::clock::Clock;
use network::events::{Events, MAX_WAITING, Receiver};
use serde_json::{Value, json};

use crate::channel::{Came, Channel, Fingerprint, Outgoing};
use crate::device::Device;
use crate::error::{Error, Result};
use crate::identity;
use crate::media::{IdleReason, Media, MediaStatus, PlayerState, TextTrackStyle, Volume};
use crate::proto::{CONNECTION, CastMessage, HEARTBEAT, MEDIA, PLATFORM, RECEIVER, SENDER, kind};

/// The id of the Default Media Receiver, which is Google's standard player
/// application.
pub const DEFAULT_MEDIA_RECEIVER: &str = "CC1AD845";

/// How often to ping the device, and how long it may say nothing before
/// it's taken to be gone.
pub(crate) const HEARTBEAT_EVERY: Duration = Duration::from_secs(5);
pub(crate) const SILENCE: Duration = Duration::from_secs(15);

/// How long a device has to answer: a request, launching the app, and
/// loading what's cast, which it fetches first.
const ANSWER: Duration = Duration::from_secs(10);
const LAUNCH: Duration = Duration::from_secs(20);
const LOAD: Duration = Duration::from_secs(30);
/// How often a device is asked again how the app is, while it starts.
const ASK_AGAIN: Duration = Duration::from_millis(250);
/// How long before what it plays ends a device gets the next item, in
/// seconds.
const PRELOAD: f64 = 10.0;
/// How many of what was loaded before are known to have been ours.
const MAX_BEFORE: usize = 8;

/// How to start loaded media.
#[derive(Clone, PartialEq, Debug)]
pub struct Load {
    /// The position where playback starts, in seconds.
    pub start: f64,
    /// Whether playback starts immediately. If it is `false`, the media is
    /// loaded and paused.
    pub autoplay: bool,
    /// The ids of the text tracks to show.
    pub active_tracks: Vec<u32>,
    /// The style of the text tracks. `None` uses the setting of the device.
    pub style: Option<TextTrackStyle>,
}

impl Default for Load {
    fn default() -> Self {
        Self {
            start: 0.0,
            autoplay: true,
            active_tracks: Vec::new(),
            style: None,
        }
    }
}

/// A change that a session reports.
#[derive(Clone, PartialEq, Debug)]
pub enum Event {
    /// The status of the media changed.
    Media(MediaStatus),
    /// The volume of the device changed.
    Volume(Volume),
    /// The cast is over. This is the last event.
    Ended(Ended),
}

/// The reason that a cast is over.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ended {
    /// The device is gone, or does not answer anymore.
    Gone,
    /// The application was closed on the device, or another sender started a
    /// different application.
    Stopped,
    /// Another sender loaded different media.
    Replaced,
}

/// What the device was given to play next.
struct Next {
    url: String,
    /// The device's id for it in its queue, once it says.
    item: Option<u64>,
}

impl Next {
    /// Whether `status` is of it.
    fn is_played(&self, status: &MediaStatus) -> bool {
        status.url.as_ref() == Some(&self.url) || (self.item.is_some() && status.item == self.item)
    }
}

#[derive(Default)]
struct State {
    /// The launched app's session, and where its messages go.
    app_session: Option<String>,
    transport: Option<String>,
    /// What's loaded, as the device numbers it.
    media_session: Option<u64>,
    /// What was loaded before, the last few: what's said of them since,
    /// as each going idle once the next is loaded, is of no matter.
    before: VecDeque<u64>,
    /// The request id of a LOAD under way.
    loading: Option<u32>,
    next: Option<Next>,
    volume: Option<Volume>,
    /// What's playing, as it was last told.
    told: Option<MediaStatus>,
    /// What's news of all that, till it's told.
    news: VecDeque<Event>,
    stage: Stage,
}

/// How far a cast is.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Stage {
    #[default]
    On,
    /// As `On`, but we are ending it, so it ending isn't news.
    Ending,
    /// Nothing the device says counts any more, and nothing is asked of it.
    Over,
}

impl State {
    /// What the device plays is `media_session` from now on; what's said of
    /// the one before is of no matter.
    fn number(&mut self, media_session: u64) {
        if let Some(old) = self.media_session.replace(media_session)
            && old != media_session
        {
            if self.before.len() == MAX_BEFORE {
                self.before.pop_front();
            }
            self.before.push_back(old);
        }
    }

    /// Take in that it plays what it was given to play next, if `status` is
    /// of that.
    fn go_on(&mut self, status: &mut MediaStatus) {
        if let Some(next) = self.next.take_if(|next| next.is_played(status)) {
            self.number(status.media_session);
            status.url = Some(next.url);
        }
    }

    /// Where `status` doesn't say what it plays, it's what it was told to
    /// last.
    fn identify(&self, status: &mut MediaStatus) {
        if status.url.is_none()
            && let Some(told) = &self.told
            && (told.media_session, told.item) == (status.media_session, status.item)
        {
            status.url.clone_from(&told.url);
        }
    }

    /// Learn the id of what it's to play next, from the queue in `status`.
    fn learn_next(&mut self, status: &Value) {
        let Some(next) = self.next.as_mut().filter(|next| next.item.is_none()) else {
            return;
        };
        next.item = (status["items"].as_array().into_iter().flatten())
            .find(|item| MediaStatus::url_of(&item["media"]).as_ref() == Some(&next.url))
            .and_then(|item| item["itemId"].as_u64());
    }

    /// Keep `event` till it's told, unless many wait already.
    fn tell(&mut self, event: Event) {
        if self.news.len() < MAX_WAITING {
            self.news.push_back(event);
        }
    }

    /// The cast is over, which is news unless we ended it: told however
    /// much else waits to be.
    fn end(&mut self, why: Ended) {
        if mem::replace(&mut self.stage, Stage::Over) == Stage::On {
            log::info!("chromecast: the cast ended: {why:?}");
            self.news.push_back(Event::Ended(why));
        }
    }

    /// Take what the device said; says if the cast is over.
    fn take(&mut self, message: &CastMessage, payload: &Value) -> Option<Ended> {
        let source = message.source_id.as_str();
        match (message.namespace.as_str(), kind(payload)) {
            (CONNECTION, "CLOSE") if source == PLATFORM => Some(Ended::Gone),
            (CONNECTION, "CLOSE") => {
                (self.transport.as_deref() == Some(source)).then_some(Ended::Stopped)
            }
            (RECEIVER, "RECEIVER_STATUS") => self.receiver_status(payload),
            (MEDIA, "MEDIA_STATUS") => self.media_status(payload),
            _ => None,
        }
    }

    fn receiver_status(&mut self, payload: &Value) -> Option<Ended> {
        let status = &payload["status"];
        if let Some(volume) = Volume::read(&status["volume"])
            && self.volume != Some(volume)
        {
            self.volume = Some(volume);
            self.tell(Event::Volume(volume));
        }
        let ours = self.app_session.as_deref()?;
        let running = status["applications"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|app| app["sessionId"].as_str() == Some(ours));
        (!running).then_some(Ended::Stopped)
    }

    /// Take in a MEDIA_STATUS, and tell what's playing as its last status
    /// says, if that's news: a message can hold any number of them.
    fn media_status(&mut self, payload: &Value) -> Option<Ended> {
        let request = payload["requestId"].as_u64();
        let mut last = None;
        for said in payload["status"].as_array().into_iter().flatten() {
            let Some(mut status) = MediaStatus::read(said) else {
                continue;
            };
            self.learn_next(said);
            self.go_on(&mut status);
            self.identify(&mut status);
            if self.loading.is_some() {
                // Ours once the LOAD's answer says so; until then, whatever
                // it says is about what was before.
                if self.loading.map(u64::from) == request {
                    self.number(status.media_session);
                }
            } else {
                if self.before.contains(&status.media_session) {
                    continue;
                }
                if let Some(ours) = self.media_session {
                    let replaced = status.media_session != ours
                        || status.state == PlayerState::Idle(Some(IdleReason::Interrupted));
                    if replaced {
                        return Some(Ended::Replaced);
                    }
                }
            }
            last = Some(status);
        }
        if let Some(status) = last
            && self.told.as_ref() != Some(&status)
        {
            self.told = Some(status.clone());
            self.tell(Event::Media(status));
        }
        None
    }
}

/// When the other side of a connection is pinged, and when it's silent for
/// too long.
pub(crate) struct Heartbeat {
    ping: Instant,
    silent: Instant,
}

/// What a connection's heartbeat calls for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Beat {
    None,
    /// Ping the other side.
    Ping,
    /// End it: the other side said nothing for `SILENCE`.
    Silent,
}

impl Heartbeat {
    /// Of a connection made at `connected`.
    pub fn new(connected: Instant) -> Self {
        Self {
            ping: connected + HEARTBEAT_EVERY,
            silent: connected + SILENCE,
        }
    }

    /// The other side said something at `now`.
    pub fn heard(&mut self, now: Instant) {
        self.silent = now + SILENCE;
    }

    /// What it calls for at `now`: a ping once every `HEARTBEAT_EVERY`.
    pub fn beat(&mut self, now: Instant) -> Beat {
        if now >= self.silent {
            return Beat::Silent;
        }
        if now >= self.ping {
            self.ping = now + HEARTBEAT_EVERY;
            return Beat::Ping;
        }
        Beat::None
    }

    /// When to look at it again.
    pub fn until(&self) -> Instant {
        self.ping.min(self.silent)
    }
}

/// Read what the device says over `channel`, passed on as `heard`, and ping
/// it every `HEARTBEAT_EVERY` from `connected`, by the channel's clock, till
/// the connection ends. It's ended here once the device has said nothing
/// for `SILENCE`.
fn read(
    mut channel: Channel,
    outgoing: &Outgoing,
    heard: &Events<CastMessage>,
    connected: Instant,
) {
    let clock = channel.clock().clone();
    let say = |to: &str, payload: &Value| {
        // Gone, the next read says so.
        let _ = outgoing.send(&CastMessage::json(SENDER, to, HEARTBEAT, payload));
    };
    let mut heartbeat = Heartbeat::new(connected);
    loop {
        let now = clock.now();
        // Nothing more is read till there's room for it: whether the device
        // is silent isn't known meanwhile.
        let full = heard.is_full();
        if full {
            heartbeat.heard(now);
        }
        match heartbeat.beat(now) {
            Beat::Silent => {
                log::info!("chromecast: the device stopped answering");
                return;
            }
            Beat::Ping => say(PLATFORM, &json!({"type": "PING"})),
            Beat::None => {}
        }
        let until = heartbeat.until();
        let came = if full {
            channel.pause(until).map(|open| match open {
                true => Came::Late,
                false => Came::Closed,
            })
        } else {
            channel.next(Some(until))
        };
        match came {
            Ok(Came::Message(message)) => {
                heartbeat.heard(clock.now());
                if message.namespace != HEARTBEAT {
                    heard.send(message);
                } else if kind(&message.payload()) == "PING" {
                    say(&message.source_id, &json!({"type": "PONG"}));
                }
            }
            Ok(Came::Late) => {}
            Ok(Came::Closed) => return,
            Err(err) => {
                log::debug!("chromecast: {err}");
                return;
            }
        }
    }
}

/// A cast to one device.
///
/// A session is a [`Stream`] of its [events](Event). It takes in what the
/// device said only when you ask for an event or make a request, so ask for
/// events regularly.
pub struct Session {
    /// What the device says, but for its heartbeat, in order.
    heard: Receiver<CastMessage>,
    outgoing: Outgoing,
    next_request: u32,
    state: State,
    /// What the launch goes by.
    clock: Clock,
    /// The thread that has the connection.
    reader: Option<JoinHandle<()>>,
    /// What the device is known by.
    identity: Fingerprint,
}

/// What `payload`, an answer to the request `what`, comes to: not a refusal.
fn answered(what: String, payload: Value) -> Result<Value> {
    match kind(&payload) {
        "LOAD_FAILED"
        | "LOAD_CANCELLED"
        | "INVALID_REQUEST"
        | "INVALID_PLAYER_STATE"
        | "LAUNCH_ERROR"
        | "ERROR" => Err(Error::Refused {
            request: what,
            reason: payload["reason"]
                .as_str()
                .or(payload["detailedErrorCode"].as_str())
                .unwrap_or(kind(&payload))
                .to_owned(),
        }),
        _ => Ok(payload),
    }
}

impl Session {
    /// Connects to `device` and starts the Default Media Receiver on it.
    ///
    /// Pass the fingerprint from an earlier session as `known`. Pass `None`
    /// for the first connection, which accepts any device.
    ///
    /// # Errors
    ///
    /// Returns [`Error::CertificateChanged`] if the device does not match
    /// `known`. No command was sent in that case. Returns another error if the
    /// device cannot be reached, refuses, or does not answer in time.
    pub fn connect(device: &Device, known: Option<Fingerprint>) -> Result<Self> {
        Self::timed_by(device, known, Clock::system())
    }

    /// Connects in the same way as [`connect`](Self::connect), but measures
    /// time with `clock`.
    ///
    /// The clock controls the connection, the heartbeat, the time after which a
    /// silent device counts as gone, and the wait for the application. The
    /// answers to requests always use the clock of the system.
    ///
    /// # Errors
    ///
    /// Returns an error in the same cases as [`connect`](Self::connect).
    #[cfg(any(test, feature = "fake"))]
    pub fn connect_with_clock(
        device: &Device,
        known: Option<Fingerprint>,
        clock: Clock,
    ) -> Result<Self> {
        Self::timed_by(device, known, clock)
    }

    fn timed_by(device: &Device, known: Option<Fingerprint>, clock: Clock) -> Result<Self> {
        let (outgoing, mut channel, certificate) =
            Channel::connect_with_clock(&device.addresses, &clock)?;
        let identity = match identity::of(&outgoing, &mut channel, &certificate, known) {
            Ok(identity) => identity,
            Err(err) => {
                channel.close();
                return Err(err);
            }
        };
        let (passing, heard) = network::events::events();
        // While the app starts too.
        let connected = clock.now();
        let sending = outgoing.clone();
        let reader = thread::Builder::new()
            .name("chromecast session".into())
            .spawn(move || read(channel, &sending, &passing, connected))?;
        let mut session = Self {
            heard,
            outgoing,
            next_request: 1,
            state: State::default(),
            clock,
            reader: Some(reader),
            identity,
        };
        session.send(CONNECTION, PLATFORM, &json!({"type": "CONNECT"}));
        session.launch()?;
        Ok(session)
    }

    /// Returns the next event, or `None` if there is none now. This does not
    /// wait for one.
    ///
    /// The session as a [`Stream`] gives the same events, and wakes a task when
    /// there is another.
    pub fn hear(&mut self) -> Option<Event> {
        match self.poll_event(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(event) => event,
            Poll::Pending => None,
        }
    }

    fn poll_event(&mut self, context: &mut Context<'_>) -> Poll<Option<Event>> {
        loop {
            if let Some(event) = self.state.news.pop_front() {
                return Poll::Ready(Some(event));
            }
            if self.state.stage == Stage::Over {
                return Poll::Ready(None);
            }
            match ready!(Pin::new(&mut self.heard).poll_next(context)) {
                Some(message) => drop(self.take(&message)),
                None => self.over(Ended::Gone),
            }
        }
    }

    /// Take in `message`, which the device said, and give back what it says.
    fn take(&mut self, message: &CastMessage) -> Value {
        // There's room for another.
        self.outgoing.nudge();
        let payload = message.payload();
        if let Some(why) = self.state.take(message, &payload) {
            self.over(why);
        }
        payload
    }

    /// The cast is over, and with it the connection.
    fn over(&mut self, why: Ended) {
        self.state.end(why);
        self.outgoing.close();
    }

    /// Tell the device: where it's gone, that's heard as what it says ends.
    fn send(&self, namespace: &str, destination: &str, payload: &Value) {
        let message = CastMessage::json(SENDER, destination, namespace, payload);
        let _ = self.outgoing.send(&message);
    }

    fn next_id(&mut self) -> u32 {
        let id = self.next_request;
        self.next_request = id.wrapping_add(1);
        id
    }

    /// Send `payload` as request `id` and wait up to `timeout` for the
    /// answer, which isn't to be a refusal. What else the device says
    /// meanwhile is taken in, be it a late answer to one before.
    fn request_as(
        &mut self,
        id: u32,
        namespace: &str,
        destination: &str,
        mut payload: Value,
        timeout: Duration,
    ) -> Result<Value> {
        if self.state.stage == Stage::Over {
            return Err(Error::Ended);
        }
        let what = kind(&payload).to_owned();
        payload["requestId"] = id.into();
        let clock = Clock::system();
        let until = clock.now() + timeout;
        self.send(namespace, destination, &payload);
        while self.state.stage != Stage::Over {
            match self.heard.recv_until(until, &clock) {
                Ok(message) => {
                    // The answer to a request goes to it even when it ends
                    // the cast, as the answer to STOP does.
                    let payload = self.take(&message);
                    if payload["requestId"].as_u64() == Some(id.into()) {
                        return answered(what, payload);
                    }
                    // However much else it says.
                    if clock.now() >= until {
                        return Err(Error::Timeout(what));
                    }
                }
                Err(RecvTimeoutError::Timeout) => return Err(Error::Timeout(what)),
                Err(RecvTimeoutError::Disconnected) => self.over(Ended::Gone),
            }
        }
        Err(Error::Ended)
    }

    fn request(
        &mut self,
        namespace: &str,
        destination: &str,
        payload: Value,
        timeout: Duration,
    ) -> Result<Value> {
        let id = self.next_id();
        self.request_as(id, namespace, destination, payload, timeout)
    }

    /// Launch the app, or join it if it's running, and connect to it.
    fn launch(&mut self) -> Result<()> {
        // Read before it's asked, so when it's asked again is fixed once
        // the device has it.
        let asked = self.clock.now();
        let deadline = asked + LAUNCH;
        let mut again = asked;
        let launch = json!({"type": "LAUNCH", "appId": DEFAULT_MEDIA_RECEIVER});
        let mut status = self.request(RECEIVER, PLATFORM, launch, LAUNCH)?;
        // It may answer before the app is up; it's there once it says so.
        // Till then it's asked again every `ASK_AGAIN` from when it was
        // asked to launch it, at once for a time already past, till the
        // next time would be past the time it has.
        let app = loop {
            let app = status["status"]["applications"]
                .as_array()
                .into_iter()
                .flatten()
                .find(|app| {
                    app["appId"] == DEFAULT_MEDIA_RECEIVER && app["transportId"].is_string()
                })
                .cloned();
            if let Some(app) = app {
                break app;
            }
            again += ASK_AGAIN;
            if again > deadline {
                return Err(Error::Timeout("LAUNCH".into()));
            }
            self.clock.sleep_until(again);
            let get = json!({"type": "GET_STATUS"});
            status = self.request(RECEIVER, PLATFORM, get, ANSWER)?;
        };
        let transport = app["transportId"].as_str().unwrap_or_default().to_owned();
        self.send(CONNECTION, &transport, &json!({"type": "CONNECT"}));
        self.state.app_session = app["sessionId"].as_str().map(str::to_owned);
        self.state.transport = Some(transport);
        self.state.volume = Volume::read(&status["status"]["volume"]);
        Ok(())
    }

    fn transport(&self) -> Result<String> {
        self.state.transport.clone().ok_or(Error::Ended)
    }

    /// What's loaded, as the device numbers it.
    fn media_session(&self) -> Result<u64> {
        (self.state.media_session).ok_or_else(|| Error::protocol("nothing loaded"))
    }

    /// The first status in a MEDIA_STATUS answer.
    fn media_answer(&self, answer: &Value) -> Result<MediaStatus> {
        let mut status = answer["status"]
            .as_array()
            .and_then(|status| status.first())
            .and_then(MediaStatus::read)
            .ok_or_else(|| Error::protocol("a media answer without the media"))?;
        self.state.identify(&mut status);
        Ok(status)
    }

    /// Loads `media`, and replaces the current media.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn load(&mut self, media: &Media, load: &Load) -> Result<MediaStatus> {
        let transport = self.transport()?;
        let payload = json!({
            "type": "LOAD",
            "media": media.json(load.style.as_ref()),
            "autoplay": load.autoplay,
            "currentTime": load.start,
            "activeTrackIds": load.active_tracks,
        });
        let id = self.next_id();
        self.state.loading = Some(id);
        // Its queue goes with what it played.
        self.state.next = None;
        let answer = self.request_as(id, MEDIA, &transport, payload, LOAD);
        self.state.loading = None;
        self.media_answer(&answer?)
    }

    /// A media command for what's loaded.
    fn command(&mut self, mut payload: Value) -> Result<MediaStatus> {
        let transport = self.transport()?;
        payload["mediaSessionId"] = self.media_session()?.into();
        let answer = self.request(MEDIA, &transport, payload, ANSWER)?;
        self.media_answer(&answer)
    }

    /// Queues `media` to play after the current media.
    ///
    /// The queue has at most one item, so this replaces an item that was
    /// queued before. When the device starts the queued media,
    /// [`MediaStatus::url`] changes.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn queue_next(&mut self, media: &Media, load: &Load) -> Result<()> {
        let insert = json!({
            "type": "QUEUE_INSERT",
            "items": [{
                "media": media.json(load.style.as_ref()),
                "autoplay": load.autoplay,
                "startTime": load.start,
                "preloadTime": PRELOAD,
                "activeTrackIds": load.active_tracks,
            }],
        });
        self.state.next = Some(Next {
            url: media.url.clone(),
            item: None,
        });
        self.command(insert).map(drop)
    }

    /// Removes the media that [`queue_next`](Self::queue_next) queued.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn take_back_next(&mut self) -> Result<()> {
        let Some(next) = self.state.next.take() else {
            return Ok(());
        };
        let item = (next.item).ok_or_else(|| Error::protocol("a queue without its items"))?;
        self.command(json!({"type": "QUEUE_REMOVE", "itemIds": [item]}))
            .map(drop)
    }

    /// Starts or resumes playback.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn play(&mut self) -> Result<MediaStatus> {
        self.command(json!({"type": "PLAY"}))
    }

    /// Pauses playback.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn pause(&mut self) -> Result<MediaStatus> {
        self.command(json!({"type": "PAUSE"}))
    }

    /// Moves to `position`, in seconds. The media stays paused if it was
    /// paused.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn seek(&mut self, position: f64) -> Result<MediaStatus> {
        self.command(json!({"type": "SEEK", "currentTime": position}))
    }

    /// Changes the text tracks that are shown.
    ///
    /// Pass an empty list to hide all subtitles. If `style` is `None`, the
    /// current style stays.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn set_tracks(
        &mut self,
        active: &[u32],
        style: Option<&TextTrackStyle>,
    ) -> Result<MediaStatus> {
        let mut payload = json!({"type": "EDIT_TRACKS_INFO", "activeTrackIds": active});
        if let Some(style) = style {
            payload["textTrackStyle"] = style.json();
        }
        self.command(payload)
    }

    /// Returns the fingerprint of the device. Store it, and pass it to the
    /// next [`connect`](Self::connect).
    pub fn identity(&self) -> Fingerprint {
        self.identity
    }

    /// Asks for the current status. Returns `None` if no media is loaded.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn status(&mut self) -> Result<Option<MediaStatus>> {
        let transport = self.transport()?;
        let payload = json!({"type": "GET_STATUS"});
        let answer = self.request(MEDIA, &transport, payload, ANSWER)?;
        Ok(self.media_answer(&answer).ok())
    }

    /// Changes the volume of the media, from 0.0 to 1.0. The volume of the
    /// device does not change.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn set_stream_volume(&mut self, level: f32, muted: bool) -> Result<MediaStatus> {
        self.command(json!({
            "type": "SET_VOLUME",
            "volume": {"level": level.clamp(0.0, 1.0), "muted": muted},
        }))
    }

    /// Returns the last volume that the device reported, as of the last event
    /// or request.
    pub fn volume(&self) -> Option<Volume> {
        self.state.volume
    }

    fn set_device_volume(&mut self, volume: Value) -> Result<Volume> {
        let payload = json!({"type": "SET_VOLUME", "volume": volume});
        let answer = self.request(RECEIVER, PLATFORM, payload, ANSWER)?;
        let volume = Volume::read(&answer["status"]["volume"])
            .ok_or_else(|| Error::protocol("a volume answer without the volume"))?;
        self.state.volume = Some(volume);
        Ok(volume)
    }

    /// Changes the volume of the device, from 0.0 to 1.0.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn set_volume(&mut self, level: f32) -> Result<Volume> {
        self.set_device_volume(json!({"level": level.clamp(0.0, 1.0)}))
    }

    /// Mutes or unmutes the device.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn set_muted(&mut self, muted: bool) -> Result<Volume> {
        self.set_device_volume(json!({"muted": muted}))
    }

    /// Closes the application on the device and ends the cast.
    pub fn stop(mut self) {
        self.close_app();
        // Dropped: the connection closed, and its thread joined.
    }

    /// Close the app, unless the cast is over: that ends the cast, which is
    /// no news.
    fn close_app(&mut self) {
        while let Ok(message) = self.heard.try_recv() {
            self.take(&message);
        }
        if self.state.stage == Stage::Over {
            return;
        }
        self.state.stage = Stage::Ending;
        if let Some(app) = self.state.app_session.clone() {
            let stop = json!({"type": "STOP", "sessionId": app});
            if let Err(err) = self.request(RECEIVER, PLATFORM, stop, ANSWER) {
                log::debug!("chromecast: stop: {err}");
            }
        }
    }
}

impl Stream for Session {
    type Item = Event;

    fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Event>> {
        self.get_mut().poll_event(context)
    }
}

impl Drop for Session {
    /// Leave the device as it is, and close the connection.
    fn drop(&mut self) {
        let close = json!({"type": "CLOSE"});
        if let Some(transport) = &self.state.transport {
            self.send(CONNECTION, transport, &close);
        }
        self.send(CONNECTION, PLATFORM, &close);
        self.outgoing.close();
        if let Some(reader) = self.reader.take()
            && reader.join().is_err()
        {
            log::error!("chromecast: the thread of a connection panicked");
        }
    }
}

#[cfg(test)]
#[path = "tests/session.rs"]
mod tests;
