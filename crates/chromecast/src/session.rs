//! A cast to a device.
//!
//! A session starts the Default Media Receiver on the device, then loads and
//! controls media. Each request waits for its answer. One thread reads the
//! messages of the device and reports events through a channel. Another thread
//! sends a regular heartbeat, so that both sides know that the connection
//! works.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::mem;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use network::clock::Clock;
use network::events::{Events, Receiver};
use network::lock;
use network::sync::Stop;
use serde_json::{Value, json};

use crate::channel::{Channel, Fingerprint, Incoming};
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
    /// Requests waiting for their answers: none once nothing reads them.
    waiting: HashMap<u32, mpsc::Sender<Value>>,
    stage: Stage,
}

/// How far a cast is.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Stage {
    /// A thread reads what the device says: requests wait for their
    /// answers.
    #[default]
    On,
    /// As `On`, but we are ending it, so it ending isn't news.
    Ending,
    /// Nothing reads it any more: said by the thread's end alone.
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

    /// Have request `id` wait for its `answer`: whether it does, as nothing
    /// may read answers any more.
    fn waits(&mut self, id: u32, answer: mpsc::Sender<Value>) -> bool {
        let read = self.stage != Stage::Over;
        if read {
            self.waiting.insert(id, answer);
        }
        read
    }

    /// We are ending the cast: whether it was still on.
    fn end(&mut self) -> bool {
        let on = self.stage != Stage::Over;
        if on {
            self.stage = Stage::Ending;
        }
        on
    }
}

struct Inner {
    channel: Channel,
    next_request: AtomicU32,
    state: Mutex<State>,
    events: Events<Event>,
    /// What the launch, the heartbeat and the silence go by.
    clock: Clock,
    /// When the device last said anything, by the clock: for the thread
    /// that keeps the heartbeat.
    heard: Mutex<Instant>,
    /// Told once the cast is over, which ends the heartbeat's thread.
    over: Stop,
}

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    fn send(&self, namespace: &str, destination: &str, payload: &Value) -> io::Result<()> {
        self.channel
            .send(&CastMessage::json(SENDER, destination, namespace, payload))
    }

    fn next_id(&self) -> u32 {
        self.next_request.fetch_add(1, Ordering::Relaxed)
    }

    /// Send `payload` as request `id` and wait up to `timeout` for the
    /// answer, which isn't to be a refusal.
    fn request_as(
        &self,
        id: u32,
        namespace: &str,
        destination: &str,
        mut payload: Value,
        timeout: Duration,
    ) -> Result<Value> {
        let what = kind(&payload).to_owned();
        payload["requestId"] = id.into();
        let (answer, answered) = mpsc::channel();
        if !self.state().waits(id, answer) {
            return Err(Error::Ended);
        }
        if let Err(err) = self.send(namespace, destination, &payload) {
            self.state().waiting.remove(&id);
            return Err(err.into());
        }
        let reply = match answered.recv_timeout(timeout) {
            Ok(reply) => reply,
            Err(RecvTimeoutError::Timeout) => {
                self.state().waiting.remove(&id);
                return Err(Error::Timeout(what));
            }
            Err(RecvTimeoutError::Disconnected) => return Err(Error::Ended),
        };
        match kind(&reply) {
            "LOAD_FAILED"
            | "LOAD_CANCELLED"
            | "INVALID_REQUEST"
            | "INVALID_PLAYER_STATE"
            | "LAUNCH_ERROR"
            | "ERROR" => Err(Error::Refused {
                request: what,
                reason: reply["reason"]
                    .as_str()
                    .or(reply["detailedErrorCode"].as_str())
                    .unwrap_or(kind(&reply))
                    .to_owned(),
            }),
            _ => Ok(reply),
        }
    }

    fn request(
        &self,
        namespace: &str,
        destination: &str,
        payload: Value,
        timeout: Duration,
    ) -> Result<Value> {
        self.request_as(self.next_id(), namespace, destination, payload, timeout)
    }

    /// Take what the device said; says if the cast is over.
    fn handle(&self, message: &CastMessage) -> Option<Ended> {
        let payload = message.payload();
        let source = message.source_id.as_str();
        let ended = match (message.namespace.as_str(), kind(&payload)) {
            (HEARTBEAT, "PING") => {
                let _ = self.send(HEARTBEAT, source, &json!({"type": "PONG"}));
                None
            }
            (CONNECTION, "CLOSE") if source == PLATFORM => Some(Ended::Gone),
            (CONNECTION, "CLOSE") => {
                (self.state().transport.as_deref() == Some(source)).then_some(Ended::Stopped)
            }
            (RECEIVER, "RECEIVER_STATUS") => self.receiver_status(&payload),
            (MEDIA, "MEDIA_STATUS") => self.media_status(&payload),
            _ => None,
        };
        // The answer to a request goes to it even when it ends the cast,
        // as the answer to STOP does.
        let id = payload["requestId"]
            .as_u64()
            .and_then(|id| u32::try_from(id).ok());
        if let Some(answer) = id.and_then(|id| self.state().waiting.remove(&id)) {
            let _ = answer.send(payload);
        }
        ended
    }

    fn receiver_status(&self, payload: &Value) -> Option<Ended> {
        let status = &payload["status"];
        let mut state = self.state();
        if let Some(volume) = Volume::read(&status["volume"])
            && state.volume != Some(volume)
        {
            state.volume = Some(volume);
            self.events.send(Event::Volume(volume));
        }
        let ours = state.app_session.as_deref()?;
        let running = status["applications"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|app| app["sessionId"].as_str() == Some(ours));
        (!running).then_some(Ended::Stopped)
    }

    /// Take in a MEDIA_STATUS, and tell what's playing as its last status
    /// says, if that's news: a message can hold any number of them.
    fn media_status(&self, payload: &Value) -> Option<Ended> {
        let request = payload["requestId"].as_u64();
        let mut state = self.state();
        let mut last = None;
        for said in payload["status"].as_array().into_iter().flatten() {
            let Some(mut status) = MediaStatus::read(said) else {
                continue;
            };
            state.learn_next(said);
            state.go_on(&mut status);
            state.identify(&mut status);
            if state.loading.is_some() {
                // Ours once the LOAD's answer says so; until then, whatever
                // it says is about what was before.
                if state.loading.map(u64::from) == request {
                    state.number(status.media_session);
                }
            } else {
                if state.before.contains(&status.media_session) {
                    continue;
                }
                if let Some(ours) = state.media_session {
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
            && state.told.as_ref() != Some(&status)
        {
            state.told = Some(status.clone());
            self.events.send(Event::Media(status));
        }
        None
    }

    /// Read what the device says over `incoming` on a thread of its own,
    /// till the cast is over.
    fn start_reading(self: &Arc<Self>, incoming: Incoming) -> io::Result<JoinHandle<()>> {
        let (inner, over) = (Arc::clone(self), Arc::clone(self));
        threads::start(
            "chromecast session".into(),
            move || read(&inner, incoming),
            move |ended| over.ended(ended),
        )
    }

    /// Nothing reads what the device says any more, so the cast is over.
    /// Why is told, unless we ended it, in the same step as the waiting
    /// requests are let go of and no other may wait: whoever is told that
    /// it's over finds out why. Then the heartbeat ends, and the
    /// connection.
    fn ended(&self, ended: threads::Ended<Ended>) {
        let mut state = self.state();
        let news = mem::replace(&mut state.stage, Stage::Over) == Stage::On;
        let why = ended.how().unwrap_or_else(|said| {
            log::error!("chromecast: reading what the device says stopped: {said}");
            Ended::Gone
        });
        if news {
            log::info!("chromecast: the cast ended: {why:?}");
            // However much it said that isn't read yet.
            self.events.last(Event::Ended(why));
        }
        state.waiting.clear();
        drop(state);
        self.over.stop();
        self.clock.wake();
        self.channel.close();
    }

    /// The device said something, now.
    fn heard(&self) {
        let now = self.clock.now();
        let mut heard = lock(&self.heard);
        *heard = (*heard).max(now);
    }
}

/// Read what the device says until the cast is over, each read waiting as
/// long as it takes: a thread of its own keeps the heartbeat
/// (`keep_heartbeat`). Why it's over.
fn read(inner: &Inner, mut incoming: Incoming) -> Ended {
    loop {
        match incoming.next() {
            Ok(Some(message)) => {
                inner.heard();
                if let Some(ended) = inner.handle(&message) {
                    return ended;
                }
            }
            Ok(None) => return Ended::Gone,
            Err(err) => {
                log::debug!("chromecast: {err}");
                return Ended::Gone;
            }
        }
    }
}

/// Ping the device every `HEARTBEAT_EVERY` from `pinged`, by the clock,
/// till the cast is over; once it has said nothing for `SILENCE`, close
/// the connection, which ends the cast as gone.
fn keep_heartbeat(inner: &Inner, pinged: Instant) {
    let mut ping = pinged + HEARTBEAT_EVERY;
    loop {
        let silent = *lock(&inner.heard) + SILENCE;
        if inner.clock.wait_until(ping.min(silent), &inner.over) {
            return;
        }
        let now = inner.clock.now();
        if now >= *lock(&inner.heard) + SILENCE {
            log::info!("chromecast: the device stopped answering");
            inner.channel.close();
            return;
        }
        if now >= ping {
            ping = now + HEARTBEAT_EVERY;
            let _ = inner.send(HEARTBEAT, PLATFORM, &json!({"type": "PING"}));
        }
    }
}

/// A cast to one device.
pub struct Session {
    inner: Arc<Inner>,
    reader: Option<JoinHandle<()>>,
    /// What the device is known by.
    identity: Fingerprint,
    /// The thread that keeps the heartbeat.
    heartbeat: Option<JoinHandle<()>>,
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
    pub fn connect(device: &Device, known: Option<Fingerprint>) -> Result<(Self, Receiver<Event>)> {
        Self::timed_by(device, known, Clock::system())
    }

    /// Connects in the same way as [`connect`](Self::connect), but measures
    /// time with `clock`.
    ///
    /// The clock controls the heartbeat, the time after which a silent device
    /// counts as gone, and the wait for the application. The connection itself
    /// and the answers to requests always use the clock of the system.
    ///
    /// # Errors
    ///
    /// Returns an error in the same cases as [`connect`](Self::connect).
    #[cfg(any(test, feature = "fake"))]
    pub fn connect_with_clock(
        device: &Device,
        known: Option<Fingerprint>,
        clock: Clock,
    ) -> Result<(Self, Receiver<Event>)> {
        Self::timed_by(device, known, clock)
    }

    fn timed_by(
        device: &Device,
        known: Option<Fingerprint>,
        clock: Clock,
    ) -> Result<(Self, Receiver<Event>)> {
        let system = Clock::system();
        let (channel, mut incoming, certificate) =
            Channel::connect_with_clock(&device.addresses, &system)?;
        let identity = identity::of(&channel, &mut incoming, &certificate, known, &system)
            .inspect_err(|_| channel.close())?;
        let (events, receiver) = network::events::events();
        let inner = Arc::new(Inner {
            channel,
            next_request: AtomicU32::new(1),
            state: Mutex::default(),
            events,
            heard: Mutex::new(clock.now()),
            clock,
            over: Stop::default(),
        });
        inner.send(CONNECTION, PLATFORM, &json!({"type": "CONNECT"}))?;
        let reader = inner.start_reading(incoming)?;
        let mut session = Self {
            inner,
            reader: Some(reader),
            identity,
            heartbeat: None,
        };
        session.keep_heartbeat()?;
        session.launch()?;
        Ok((session, receiver))
    }

    /// Keep the heartbeat on a thread of its own, from now, by the clock:
    /// while the app starts too.
    fn keep_heartbeat(&mut self) -> Result<()> {
        let connected = self.inner.clock.now();
        let beating = Arc::clone(&self.inner);
        self.heartbeat = Some(
            thread::Builder::new()
                .name("chromecast heartbeat".into())
                .spawn(move || keep_heartbeat(&beating, connected))?,
        );
        Ok(())
    }

    /// Launch the app, or join it if it's running, and connect to it.
    fn launch(&self) -> Result<()> {
        let clock = &self.inner.clock;
        // Read before it's asked, so when it's asked again is fixed once
        // the device has it.
        let asked = clock.now();
        let deadline = asked + LAUNCH;
        let mut again = asked;
        let launch = json!({"type": "LAUNCH", "appId": DEFAULT_MEDIA_RECEIVER});
        let mut status = self.inner.request(RECEIVER, PLATFORM, launch, LAUNCH)?;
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
            clock.sleep_until(again);
            let get = json!({"type": "GET_STATUS"});
            status = self.inner.request(RECEIVER, PLATFORM, get, ANSWER)?;
        };
        let transport = app["transportId"].as_str().unwrap_or_default().to_owned();
        {
            let mut state = self.inner.state();
            state.app_session = app["sessionId"].as_str().map(str::to_owned);
            state.transport = Some(transport.clone());
            state.volume = Volume::read(&status["status"]["volume"]);
        }
        self.inner
            .send(CONNECTION, &transport, &json!({"type": "CONNECT"}))?;
        Ok(())
    }

    fn transport(&self) -> Result<String> {
        self.inner.state().transport.clone().ok_or(Error::Ended)
    }

    /// What's loaded, as the device numbers it.
    fn media_session(&self) -> Result<u64> {
        self.inner
            .state()
            .media_session
            .ok_or_else(|| Error::protocol("nothing loaded"))
    }

    /// The first status in a MEDIA_STATUS answer.
    fn media_answer(&self, answer: &Value) -> Result<MediaStatus> {
        let mut status = answer["status"]
            .as_array()
            .and_then(|status| status.first())
            .and_then(MediaStatus::read)
            .ok_or_else(|| Error::protocol("a media answer without the media"))?;
        self.inner.state().identify(&mut status);
        Ok(status)
    }

    /// Loads `media`, and replaces the current media.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn load(&self, media: &Media, load: &Load) -> Result<MediaStatus> {
        let transport = self.transport()?;
        let payload = json!({
            "type": "LOAD",
            "media": media.json(load.style.as_ref()),
            "autoplay": load.autoplay,
            "currentTime": load.start,
            "activeTrackIds": load.active_tracks,
        });
        let id = self.inner.next_id();
        {
            let mut state = self.inner.state();
            state.loading = Some(id);
            // Its queue goes with what it played.
            state.next = None;
        }
        let answer = self.inner.request_as(id, MEDIA, &transport, payload, LOAD);
        self.inner.state().loading = None;
        self.media_answer(&answer?)
    }

    /// A media command for what's loaded.
    fn command(&self, mut payload: Value) -> Result<MediaStatus> {
        let transport = self.transport()?;
        payload["mediaSessionId"] = self.media_session()?.into();
        let answer = self.inner.request(MEDIA, &transport, payload, ANSWER)?;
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
    pub fn queue_next(&self, media: &Media, load: &Load) -> Result<()> {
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
        self.inner.state().next = Some(Next {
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
    pub fn take_back_next(&self) -> Result<()> {
        let Some(next) = self.inner.state().next.take() else {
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
    pub fn play(&self) -> Result<MediaStatus> {
        self.command(json!({"type": "PLAY"}))
    }

    /// Pauses playback.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn pause(&self) -> Result<MediaStatus> {
        self.command(json!({"type": "PAUSE"}))
    }

    /// Moves to `position`, in seconds. The media stays paused if it was
    /// paused.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn seek(&self, position: f64) -> Result<MediaStatus> {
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
        &self,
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
    pub fn status(&self) -> Result<Option<MediaStatus>> {
        let transport = self.transport()?;
        let payload = json!({"type": "GET_STATUS"});
        let answer = self.inner.request(MEDIA, &transport, payload, ANSWER)?;
        Ok(self.media_answer(&answer).ok())
    }

    /// Changes the volume of the media, from 0.0 to 1.0. The volume of the
    /// device does not change.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn set_stream_volume(&self, level: f32, muted: bool) -> Result<MediaStatus> {
        self.command(json!({
            "type": "SET_VOLUME",
            "volume": {"level": level.clamp(0.0, 1.0), "muted": muted},
        }))
    }

    /// Returns the last volume that the device reported.
    pub fn volume(&self) -> Option<Volume> {
        self.inner.state().volume
    }

    fn set_device_volume(&self, volume: Value) -> Result<Volume> {
        let payload = json!({"type": "SET_VOLUME", "volume": volume});
        let answer = self.inner.request(RECEIVER, PLATFORM, payload, ANSWER)?;
        let volume = Volume::read(&answer["status"]["volume"])
            .ok_or_else(|| Error::protocol("a volume answer without the volume"))?;
        self.inner.state().volume = Some(volume);
        Ok(volume)
    }

    /// Changes the volume of the device, from 0.0 to 1.0.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn set_volume(&self, level: f32) -> Result<Volume> {
        self.set_device_volume(json!({"level": level.clamp(0.0, 1.0)}))
    }

    /// Mutes or unmutes the device.
    ///
    /// # Errors
    ///
    /// Returns an error if the device refuses, does not answer in time, or is
    /// gone.
    pub fn set_muted(&self, muted: bool) -> Result<Volume> {
        self.set_device_volume(json!({"muted": muted}))
    }

    /// Closes the application on the device and ends the cast.
    pub fn stop(self) {
        let app = {
            let mut state = self.inner.state();
            let on = state.end();
            state.app_session.clone().filter(|_| on)
        };
        if let Some(app) = app {
            let stop = json!({"type": "STOP", "sessionId": app});
            if let Err(err) = self.inner.request(RECEIVER, PLATFORM, stop, ANSWER) {
                log::debug!("chromecast: stop: {err}");
            }
        }
        // Dropped: the connection closed, and the threads joined.
    }
}

impl Drop for Session {
    /// Leave the device as it is, and close the connection.
    fn drop(&mut self) {
        let transport = {
            let mut state = self.inner.state();
            state.end();
            state.transport.clone()
        };
        let close = json!({"type": "CLOSE"});
        if let Some(transport) = transport {
            let _ = self.inner.send(CONNECTION, &transport, &close);
        }
        let _ = self.inner.send(CONNECTION, PLATFORM, &close);
        self.inner.channel.close();
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        // The reader ends the heartbeat's thread as it ends.
        if let Some(heartbeat) = self.heartbeat.take() {
            let _ = heartbeat.join();
        }
    }
}

#[cfg(test)]
#[path = "tests/session.rs"]
mod tests;
