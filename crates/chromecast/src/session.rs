//! A cast: the Default Media Receiver launched on a device, given a URL
//! and driven while it plays it. Requests wait for their answers, matched
//! by request id; a thread of the session's reads everything the device
//! says, keeps the heartbeat, and tells what happens over a channel. In
//! tests, another thread keeps the heartbeat by the session's clock, which
//! the test steps.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use network::clock::Clock;
use network::events::{Events, Receiver};
use network::lock;
#[cfg(any(test, feature = "fake"))]
use network::sync::Stop;
use serde_json::{Value, json};

use crate::channel::{Channel, Fingerprint, Incoming};
use crate::device::Device;
use crate::error::{Error, Result};
use crate::identity;
use crate::media::{IdleReason, Media, MediaStatus, PlayerState, TextTrackStyle, Volume};
use crate::proto::{CONNECTION, CastMessage, HEARTBEAT, MEDIA, PLATFORM, RECEIVER, SENDER, kind};

/// The Default Media Receiver, Google's app that plays a URL.
pub const DEFAULT_MEDIA_RECEIVER: &str = "CC1AD845";

/// How often to ping the device, and how long it may say nothing before
/// it's taken to be gone: in tests, from when the app is up, by the
/// session's clock.
pub(crate) const HEARTBEAT_EVERY: Duration = Duration::from_secs(5);
pub(crate) const SILENCE: Duration = Duration::from_secs(15);
/// How often the reading thread looks up to keep the heartbeat.
#[cfg(not(any(test, feature = "fake")))]
const TICK: Duration = Duration::from_millis(500);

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
const MOST_BEFORE: usize = 8;

/// How a LOAD plays.
#[derive(Clone, PartialEq, Debug)]
pub struct Load {
    /// Seconds in to start at.
    pub start: f64,
    /// Play at once, or wait paused.
    pub autoplay: bool,
    /// The text tracks to show.
    pub active_tracks: Vec<u32>,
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

/// What a session says as it goes.
#[derive(Clone, PartialEq, Debug)]
pub enum Event {
    /// What's playing, whenever it changes.
    Media(MediaStatus),
    /// The device's volume changed.
    Volume(Volume),
    /// The cast is over; nothing more comes.
    Ended(Ended),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ended {
    /// The device went away, or stopped answering.
    Gone,
    /// The app closed: on the device, or another sender launched another.
    Stopped,
    /// Another sender played something else in its place.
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
}

impl State {
    /// What the device plays is `media_session` from now on; what's said of
    /// the one before is of no matter.
    fn number(&mut self, media_session: u64) {
        if let Some(old) = self.media_session.replace(media_session)
            && old != media_session
        {
            if self.before.len() == MOST_BEFORE {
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
}

struct Inner {
    channel: Channel,
    next_request: AtomicU32,
    /// Requests waiting for their answers.
    waiting: Mutex<HashMap<u32, mpsc::Sender<Value>>>,
    state: Mutex<State>,
    ended: AtomicBool,
    /// Whether we are ending it, so it ending isn't news.
    stopping: AtomicBool,
    events: Events<Event>,
    /// What the launch goes by, and in tests the heartbeat and the
    /// silence.
    clock: Clock,
    /// When the device last said anything, by the clock: for the thread
    /// that keeps the heartbeat in tests.
    #[cfg(any(test, feature = "fake"))]
    heard: Mutex<Instant>,
    /// Told once the cast is over, which ends the heartbeat's thread.
    #[cfg(any(test, feature = "fake"))]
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
        lock(&self.waiting).insert(id, answer);
        if self.ended.load(Ordering::Relaxed) {
            lock(&self.waiting).remove(&id);
            return Err(Error::Ended);
        }
        if let Err(err) = self.send(namespace, destination, &payload) {
            lock(&self.waiting).remove(&id);
            return Err(err.into());
        }
        let reply = match answered.recv_timeout(timeout) {
            Ok(reply) => reply,
            Err(RecvTimeoutError::Timeout) => {
                lock(&self.waiting).remove(&id);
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
        if let Some(answer) = id.and_then(|id| lock(&self.waiting).remove(&id)) {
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

    /// The cast is over: the waiting requests too, the heartbeat, and the
    /// connection.
    fn end(&self, why: Option<Ended>) {
        self.ended.store(true, Ordering::Relaxed);
        lock(&self.waiting).clear();
        #[cfg(any(test, feature = "fake"))]
        {
            self.over.stop();
            self.clock.wake();
        }
        if let Some(why) = why
            && !self.stopping.load(Ordering::Relaxed)
        {
            log::info!("chromecast: the cast ended: {why:?}");
            // However much it said that isn't read yet.
            self.events.last(Event::Ended(why));
        }
        self.channel.close();
    }

    /// The device said something, now.
    #[cfg(any(test, feature = "fake"))]
    fn heard(&self) {
        let now = self.clock.now();
        let mut heard = lock(&self.heard);
        *heard = (*heard).max(now);
    }
}

/// Read what the device says until the cast is over, keeping the
/// heartbeat: each read waits a `TICK` at most, so it pings in time.
#[cfg(not(any(test, feature = "fake")))]
fn read(inner: &Inner, mut incoming: Incoming) {
    let _ = incoming.set_timeout(Some(TICK));
    let mut heard = Instant::now();
    let mut pinged = Instant::now();
    let ended = loop {
        match incoming.next() {
            Ok(Some(message)) => {
                heard = Instant::now();
                if let Some(ended) = inner.handle(&message) {
                    break Some(ended);
                }
            }
            Ok(None) => break Some(Ended::Gone),
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(err) => {
                log::debug!("chromecast: {err}");
                break Some(Ended::Gone);
            }
        }
        if heard.elapsed() > SILENCE {
            log::info!("chromecast: the device stopped answering");
            break Some(Ended::Gone);
        }
        if pinged.elapsed() >= HEARTBEAT_EVERY {
            pinged = Instant::now();
            let _ = inner.send(HEARTBEAT, PLATFORM, &json!({"type": "PING"}));
        }
    };
    inner.end(ended);
}

/// Read what the device says until the cast is over, each read waiting as
/// long as it takes: in tests, a thread of its own keeps the heartbeat
/// (`keep_heartbeat`).
#[cfg(any(test, feature = "fake"))]
fn read(inner: &Inner, mut incoming: Incoming) {
    let ended = loop {
        match incoming.next() {
            Ok(Some(message)) => {
                inner.heard();
                if let Some(ended) = inner.handle(&message) {
                    break Some(ended);
                }
            }
            Ok(None) => break Some(Ended::Gone),
            Err(err) => {
                log::debug!("chromecast: {err}");
                break Some(Ended::Gone);
            }
        }
    };
    inner.end(ended);
}

/// Ping the device every `HEARTBEAT_EVERY` from `pinged`, by the clock,
/// till the cast is over; once it has said nothing for `SILENCE`, close
/// the connection, which ends the cast as gone. In tests, which step the
/// clock, in the reading thread's place.
#[cfg(any(test, feature = "fake"))]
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

/// A cast to a device.
pub struct Session {
    inner: Arc<Inner>,
    reader: Option<JoinHandle<()>>,
    /// What the device is known by.
    identity: Fingerprint,
    /// The thread that keeps the heartbeat in tests.
    #[cfg(any(test, feature = "fake"))]
    heartbeat: Option<JoinHandle<()>>,
}

impl Session {
    /// Connect to `device` and launch the Default Media Receiver on it.
    /// The device is the one `known`, if one is, or fails as
    /// `CertificateChanged` before it's told anything; the first time, any
    /// is taken (`identity`).
    pub fn connect(device: &Device, known: Option<Fingerprint>) -> Result<(Self, Receiver<Event>)> {
        Self::timed_by(device, known, Clock::system())
    }

    /// As `connect`, with the heartbeat, the silence after which the cast
    /// ends, and the launch's wait for the app read off `clock`: as a test
    /// has it, stepping the clock. The heartbeat starts once this returns,
    /// and waits on the clock till the cast is over. The connection, and
    /// each request's wait for its answer, go by the system's time still:
    /// a write under way as a test stepped past how long it may wait would
    /// be taken for a device that takes nothing.
    #[cfg(any(test, feature = "fake"))]
    pub fn connect_by(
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
            Channel::connect_timed_by(&device.addresses, &system)?;
        let identity = identity::of(&channel, &mut incoming, &certificate, known, &system)
            .inspect_err(|_| channel.close())?;
        let (events, receiver) = network::events::events();
        let inner = Arc::new(Inner {
            channel,
            next_request: AtomicU32::new(1),
            waiting: Mutex::default(),
            state: Mutex::default(),
            ended: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            events,
            #[cfg(any(test, feature = "fake"))]
            heard: Mutex::new(clock.now()),
            clock,
            #[cfg(any(test, feature = "fake"))]
            over: Stop::default(),
        });
        inner.send(CONNECTION, PLATFORM, &json!({"type": "CONNECT"}))?;
        let reading = Arc::clone(&inner);
        let reader = thread::Builder::new()
            .name("chromecast session".into())
            .spawn(move || read(&reading, incoming))?;
        #[cfg_attr(
            not(any(test, feature = "fake")),
            expect(unused_mut, reason = "the reader keeps the heartbeat")
        )]
        let mut session = Self {
            inner,
            reader: Some(reader),
            identity,
            #[cfg(any(test, feature = "fake"))]
            heartbeat: None,
        };
        session.launch()?;
        #[cfg(any(test, feature = "fake"))]
        session.keep_heartbeat()?;
        Ok((session, receiver))
    }

    /// Keep the heartbeat on a thread of its own, from now, by the clock:
    /// in tests, in the reader's place. It starts with the app up, which
    /// the device has just said.
    #[cfg(any(test, feature = "fake"))]
    fn keep_heartbeat(&mut self) -> Result<()> {
        let launched = self.inner.clock.now();
        self.inner.heard();
        let beating = Arc::clone(&self.inner);
        self.heartbeat = Some(
            thread::Builder::new()
                .name("chromecast heartbeat".into())
                .spawn(move || keep_heartbeat(&beating, launched))?,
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

    /// Have it play `media`, as `load` says.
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

    /// Have it go on to `media` by itself, as `load` says, once what it
    /// plays ends: `MediaStatus::url` says when it did. It's one item at
    /// most: what was to be next is taken back first (`take_back_next`).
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

    /// Have it end with what it plays, not go on to what `queue_next` gave
    /// it.
    pub fn take_back_next(&self) -> Result<()> {
        let Some(next) = self.inner.state().next.take() else {
            return Ok(());
        };
        let item = (next.item).ok_or_else(|| Error::protocol("a queue without its items"))?;
        self.command(json!({"type": "QUEUE_REMOVE", "itemIds": [item]}))
            .map(drop)
    }

    pub fn play(&self) -> Result<MediaStatus> {
        self.command(json!({"type": "PLAY"}))
    }

    pub fn pause(&self) -> Result<MediaStatus> {
        self.command(json!({"type": "PAUSE"}))
    }

    /// Go to `position` seconds in, playing or paused as it was.
    pub fn seek(&self, position: f64) -> Result<MediaStatus> {
        self.command(json!({"type": "SEEK", "currentTime": position}))
    }

    /// Show these text tracks (none for no subtitles), looking as `style`
    /// says, or as they did.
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

    /// What to know the device by when it's connected to again.
    pub fn identity(&self) -> Fingerprint {
        self.identity
    }

    /// What it's doing now, if anything is loaded: in whichever media
    /// session, as it may go on to what's next in another, and refuse to
    /// say anything of the one before.
    pub fn status(&self) -> Result<Option<MediaStatus>> {
        let transport = self.transport()?;
        let payload = json!({"type": "GET_STATUS"});
        let answer = self.inner.request(MEDIA, &transport, payload, ANSWER)?;
        Ok(self.media_answer(&answer).ok())
    }

    /// The volume of what it plays, 0 to 1, apart from the device's own.
    pub fn set_stream_volume(&self, level: f32, muted: bool) -> Result<MediaStatus> {
        self.command(json!({
            "type": "SET_VOLUME",
            "volume": {"level": level.clamp(0.0, 1.0), "muted": muted},
        }))
    }

    /// The device's volume, as it last said.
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

    /// The device's volume, 0 to 1.
    pub fn set_volume(&self, level: f32) -> Result<Volume> {
        self.set_device_volume(json!({"level": level.clamp(0.0, 1.0)}))
    }

    pub fn set_muted(&self, muted: bool) -> Result<Volume> {
        self.set_device_volume(json!({"muted": muted}))
    }

    /// End the cast: the app closed on the device, and the connection.
    pub fn stop(self) {
        self.inner.stopping.store(true, Ordering::Relaxed);
        let app = self.inner.state().app_session.clone();
        if let Some(app) = app
            && !self.inner.ended.load(Ordering::Relaxed)
        {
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
        self.inner.stopping.store(true, Ordering::Relaxed);
        let transport = self.inner.state().transport.clone();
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
        #[cfg(any(test, feature = "fake"))]
        if let Some(heartbeat) = self.heartbeat.take() {
            let _ = heartbeat.join();
        }
    }
}

#[cfg(test)]
#[path = "tests/session.rs"]
mod tests;
