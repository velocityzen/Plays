//! A session with a renderer.
//!
//! Each command is a request that waits for its answer. The session learns the
//! state of the renderer in two ways. It subscribes to events, and it asks for
//! the position each time that its owner polls it. A thread receives the events
//! and forwards them. The session applies them when its owner uses it. If the
//! renderer stops answering, the session ends.

use std::collections::VecDeque;
use std::io;
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::TryRecvError;
use std::task::{Context, Poll, Waker, ready};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use futures_core::Stream;
use network::clock::Clock;
use network::events::{Events, MAX_WAITING, Receiver, events};
use network::listening::{Listener, Stopper};

use crate::device::{Device, Service};
use crate::error::{Error, Result};
use crate::http::{self, Deadline, Message, Url};
use crate::media::{self, Media, Position, Status, TransportState, Volume};
use crate::soap::{self, Answer, Fault};
use crate::xml::Element;

/// How long it has to say where it is, or to renew a subscription, as its
/// owner waits meanwhile.
const POLL_ANSWER: Duration = Duration::from_secs(3);
/// How many polls in a row may go unanswered before it's taken to be gone.
pub(crate) const GONE_AFTER: u32 = 3;
/// Without events for the volume, how many polls go between asking it.
const VOLUME_EVERY: u32 = 5;
/// Polled often, how many polls go between asking what it's doing, without
/// events for it; where it is is asked each time. Each is a connection of
/// its own.
const STATE_EVERY: u32 = 3;
/// How long a subscription is asked for, and how long one lasts that
/// doesn't say.
const SUBSCRIBE_FOR: &str = "Second-300";
const SUBSCRIBED: Duration = Duration::from_secs(300);
/// How long a subscription is taken to last, whatever the renderer says.
const SHORTEST_SUBSCRIPTION: Duration = Duration::from_secs(30);
const LONGEST_SUBSCRIPTION: Duration = Duration::from_secs(3600);
/// How late an event that it plays may come, once it was told to.
const EVENT_WITHIN: Duration = Duration::from_secs(10);
/// How long an event or an unsubscribing has.
const BRIEF: Duration = Duration::from_secs(2);

/// A change that a session reports.
#[derive(Clone, PartialEq, Debug)]
pub enum Event {
    /// The playback status changed.
    Status(Status),
    /// The volume changed.
    Volume(Volume),
    /// The session is over. This is the last event.
    Ended(Ended),
}

/// The reason that a session is over.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ended {
    /// The renderer is gone, or does not answer anymore.
    Gone,
    /// The renderer plays something that this session did not set.
    Replaced,
}

/// The services with events subscribed to.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Evented {
    AvTransport,
    RenderingControl,
}

impl Evented {
    fn path(self) -> &'static str {
        match self {
            Self::AvTransport => "AVTransport",
            Self::RenderingControl => "RenderingControl",
        }
    }
}

struct Subscription {
    of: Evented,
    url: Url,
    sid: String,
    renew_at: Instant,
}

/// What the thread that hears its events passes on.
enum Notice {
    /// What an event said changed of a service, and when that was heard.
    Changed(Evented, Instant, Element),
    /// More came than are kept: what they said is to be asked.
    Missed,
}

/// What's known of a renderer, by what it was told, said and answered.
#[derive(Default)]
struct Kept {
    status: Status,
    volume: Option<Volume>,
    /// The URLs given it here, so what it plays can be told from what
    /// something else gave it.
    loaded: Vec<String>,
    /// Where among those what it last took to play is: it has nothing from
    /// before that to play any more, unless it's there again since.
    taken: usize,
    /// An event said it plays something not given it here; it's asked on
    /// the next poll.
    suspect: bool,
    /// What it does was last heard by asking, or as it took what it was
    /// told, and no event has said the same since: those that come may be
    /// from before.
    asked: bool,
    told_to_play: Told,
    /// How many events that it plays are yet to come of what it was told
    /// before that.
    plays_before: u32,
    /// What an event said it does, that isn't what it said when asked;
    /// it's asked again on the next poll.
    doubted: Option<TransportState>,
    /// The services an event has come from. One subscribed to is asked
    /// still until one does: its events may never reach us, as when a
    /// firewall stops them.
    heard: Vec<Evented>,
    /// An event said what's to be asked about at once.
    hurried: bool,
    /// How it came to its end, once it has.
    ended: Option<Ended>,
    /// What's news of all that, till it's told.
    news: VecDeque<Event>,
}

/// Whether it was told to play, and when it was last.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
enum Told {
    #[default]
    Never,
    /// An event that it plays is yet to come of that.
    Due(Instant),
    /// None is: it came, or something was told it since.
    Past(Instant),
}

impl Told {
    /// The event that's yet to come, if one is, isn't waited for any more:
    /// whether one was.
    fn take_due(&mut self) -> bool {
        let Self::Due(told) = *self else {
            return false;
        };
        *self = Self::Past(told);
        true
    }
}

impl Kept {
    /// Whether `url`, given it here, was given it before what it last took.
    fn is_before(&self, url: &str) -> bool {
        !self
            .loaded
            .iter()
            .skip(self.taken)
            .any(|given| given == url)
    }

    /// It's given something, or told to pause or to play, `now`: an event
    /// that it plays, where one is yet to come, is from before.
    fn tells(&mut self, now: Instant) {
        self.plays_before += u32::from(self.told_to_play.take_due());
        // Some never come, as where it was given something else before it
        // got to play.
        let recent = match self.told_to_play {
            Told::Never => false,
            Told::Due(told) | Told::Past(told) => now.duration_since(told) < EVENT_WITHIN,
        };
        if !recent {
            self.plays_before = 0;
        }
    }

    /// It's told to play, `now`.
    fn tells_to_play(&mut self, now: Instant) {
        self.tells(now);
        self.told_to_play = Told::Due(now);
    }

    /// Whether `uri` is something it wasn't given here, once it has been
    /// given something.
    fn foreign(&self, uri: &str) -> bool {
        let uri = uri.trim();
        !uri.is_empty() && !self.loaded.is_empty() && !self.loaded.iter().any(|ours| ours == uri)
    }

    /// `uri`, where it's one it was given here.
    fn ours(&self, uri: &str) -> Option<String> {
        let uri = uri.trim();
        let given = self.loaded.iter().any(|ours| ours == uri);
        given.then(|| uri.to_owned())
    }

    /// An event said it's doing `event`: whether that's to be asked about,
    /// as it said something else when asked, which may be newer. Once it was
    /// given something again, that it stopped or plays always is, as it does
    /// both each time and may say so late. But that it plays what it was
    /// told to last is news, though that may be over once it's asked; not
    /// where it's of what it was given `before` that.
    fn doubts(&mut self, event: &TransportState, before: bool) -> bool {
        let plays = *event == TransportState::Playing;
        let as_told = plays && !before && self.plays_before == 0 && self.told_to_play.take_due();
        if plays && !as_told {
            self.plays_before = self.plays_before.saturating_sub(1);
        }
        let again = self.loaded.len() > 1
            && (plays || matches!(event, TransportState::Stopped | TransportState::NoMedia));
        let news = *event != self.status.state && !as_told;
        let doubted = before || (news && (self.asked || again));
        if doubted {
            self.doubted = Some(event.clone());
        } else {
            self.asked = false;
        }
        doubted
    }

    /// Keep `event`, which is news. Those told of what it does or its volume
    /// say all of that, so where many wait the oldest is let go of.
    fn tell(&mut self, event: Event) {
        if self.news.len() >= MAX_WAITING {
            self.news.pop_front();
        }
        self.news.push_back(event);
    }

    /// The session is over, which is the last news.
    fn end(&mut self, why: Ended) {
        if self.ended.is_none() {
            log::info!("dlna: the session ended: {why:?}");
            self.ended = Some(why);
            self.news.push_back(Event::Ended(why));
        }
    }

    /// Change what it's doing, telling of it if that's news.
    fn update(&mut self, change: impl FnOnce(&mut Status)) {
        let before = self.status.clone();
        change(&mut self.status);
        if self.status != before {
            self.tell(Event::Status(self.status.clone()));
        }
    }

    /// Change its volume, telling of it if that's news.
    fn update_volume(&mut self, change: impl FnOnce(&mut Volume)) {
        let mut volume = self.volume.unwrap_or(Volume {
            level: 0.0,
            muted: false,
        });
        change(&mut volume);
        if self.volume != Some(volume) {
            self.volume = Some(volume);
            self.tell(Event::Volume(volume));
        }
    }

    /// It took what it was told, so it `does` that from `now` on. Its events
    /// of what it did till then may still come, and some take it and don't
    /// do it, so it's asked on the next poll. It has something to play, so
    /// it can't answer that it hasn't: whatever it answers, no event has
    /// said that yet.
    fn took(&mut self, does: TransportState, now: Instant) {
        self.asked = true;
        self.doubted = Some(TransportState::NoMedia);
        self.update(|status| {
            status.doing(does, now);
        });
    }

    /// It took something to play `now`, given something before: what it was
    /// heard doing was with that. If it played, it's to get going again,
    /// till it's heard what it does.
    fn given_again(&mut self, now: Instant) {
        self.tells(now);
        let does = match self.status.state.clone() {
            TransportState::Playing => TransportState::Transitioning,
            does => does,
        };
        self.took(does, now);
    }

    /// It answered what it does, asked for what an event said, `doubted`, if
    /// one was, and where it is: each with when it was so. What it does
    /// without events isn't asked each time.
    fn answered(
        &mut self,
        doubted: Option<&TransportState>,
        does: Option<(TransportState, Instant)>,
        (position, heard): (Position, Instant),
    ) {
        if let Some((does, _)) = &does {
            // As the event said: its events have caught up.
            self.asked = doubted != Some(does);
        }
        let playing = (position.track_uri.as_deref()).and_then(|uri| self.ours(uri));
        self.update(|status| {
            if let Some((does, at)) = does {
                status.doing(does, at);
            }
            if let Some(url) = playing {
                status.playing(&url, heard);
            }
            status.heard_at(position.position, heard);
            if position.duration.is_some() {
                status.duration = position.duration;
            }
        });
    }

    /// Take in what its events said, `now`.
    fn take(&mut self, notice: &Notice, now: Instant) {
        match notice {
            Notice::Changed(of, at, last_change) => {
                if !self.heard.contains(of) {
                    self.heard.push(*of);
                }
                self.changed(*of, last_change, *at, now);
            }
            Notice::Missed => {
                log::info!("dlna: more events than are kept, asking what they said");
                self.heard.clear();
                self.doubted = Some(self.status.state.clone());
                self.suspect = true;
                self.hurried = true;
            }
        }
    }

    /// An event's LastChange, from `of`, heard `at` and taken in `now`. What
    /// it does and plays counts from now on: where it was asked where it is
    /// since the event came, that may be of before.
    fn changed(&mut self, of: Evented, last_change: &Element, at: Instant, now: Instant) {
        let instance = last_change
            .children("InstanceID")
            .find(|instance| instance.attribute("val") == Some("0"))
            .or_else(|| last_change.child("InstanceID"));
        let Some(instance) = instance else {
            return;
        };
        let value = |name: &str| {
            instance
                .children(name)
                .find(|value| {
                    value
                        .attribute("channel")
                        .is_none_or(|channel| channel == "Master")
                })
                .and_then(|value| value.attribute("val"))
        };
        match of {
            Evented::AvTransport => {
                let uri = value("AVTransportURI").or(value("CurrentTrackURI"));
                self.suspect |= uri.is_some_and(|uri| self.foreign(uri));
                let playing = uri.and_then(|uri| self.ours(uri));
                let before = (playing.as_ref()).is_some_and(|url| self.is_before(url));
                let does = value("TransportState").map(TransportState::parse);
                let doubted = (does.as_ref()).is_some_and(|does| self.doubts(does, before));
                if doubted || before {
                    self.hurried = true;
                    return;
                }
                let duration = value("CurrentTrackDuration")
                    .or(value("CurrentMediaDuration"))
                    .and_then(media::seconds)
                    .filter(|duration| *duration > 0.0);
                let position = value("RelativeTimePosition").and_then(media::seconds);
                // Asked where it is at once, which events seldom say.
                self.hurried |= (does.as_ref()).is_some_and(|does| *does != self.status.state)
                    || (playing.is_some() && playing != self.status.url);
                self.update(|status| {
                    if let Some(url) = playing {
                        status.playing(&url, now);
                    }
                    if let Some(does) = does {
                        status.doing(does, now);
                    }
                    if duration.is_some() {
                        status.duration = duration;
                    }
                    if position.is_some() {
                        status.heard_at(position, at);
                    }
                });
            }
            Evented::RenderingControl => {
                let level = value("Volume").and_then(|level| level.parse::<f32>().ok());
                let muted = value("Mute").map(|muted| muted == "1" || muted == "true");
                if level.is_some() || muted.is_some() {
                    self.update_volume(|volume| {
                        if let Some(level) = level {
                            volume.level = (level / 100.0).clamp(0.0, 1.0);
                        }
                        if let Some(muted) = muted {
                            volume.muted = muted;
                        }
                    });
                }
            }
        }
    }
}

/// Where a renderer is to send events: to `listening`, without the zone
/// it's in, which is this computer's own.
fn callback(listening: SocketAddr, token: &str) -> String {
    let listening = SocketAddr::new(listening.ip(), listening.port());
    format!("http://{listening}/{token}")
}

/// A path no other session has.
pub(crate) fn token() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    format!(
        "dlna-{}-{now:08x}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

/// How long `Second-1800` or `infinite` is.
fn subscribed_for(timeout: Option<&str>) -> Duration {
    let Some(timeout) = timeout else {
        return SUBSCRIBED;
    };
    if timeout.trim().eq_ignore_ascii_case("infinite") {
        return LONGEST_SUBSCRIPTION;
    }
    let seconds = timeout
        .trim()
        .get(..7)
        .filter(|prefix| prefix.eq_ignore_ascii_case("Second-"))
        .and_then(|_| timeout.trim()[7..].parse().ok());
    seconds.map_or(SUBSCRIBED, |seconds| {
        Duration::from_secs(seconds).clamp(SHORTEST_SUBSCRIPTION, LONGEST_SUBSCRIPTION)
    })
}

/// What changed, as a NOTIFY from the renderer says.
fn last_change(message: &Message) -> Option<Element> {
    let body = Element::parse(&message.text()).ok()?;
    let last_change = body
        .children("property")
        .find_map(|property| property.child("LastChange"))?;
    Element::parse(last_change.text())
        .inspect_err(|err| log::debug!("dlna: an event's LastChange: {err}"))
        .ok()
}

/// Take the renderer's events that come to `base`, from its `addresses`
/// alone, and pass them on to `heard`, until `listener` is told to stop.
/// What comes from elsewhere is left unread: its state is still asked for
/// then, as no event of its own has come.
fn listen(
    mut listener: Listener,
    base: &str,
    addresses: &[IpAddr],
    clock: &Clock,
    heard: &Events<Notice>,
) {
    let path = |of: Evented| format!("{base}/{}", of.path());
    let transport = path(Evented::AvTransport);
    let rendering = path(Evented::RenderingControl);
    while let Some((stream, from)) = listener.take() {
        if !addresses.contains(&from) {
            log::debug!("dlna: an event from {from}, not the renderer");
            continue;
        }
        // Events are heard one at a time, so each has BRIEF as a whole:
        // one sent a byte at a time would hold up the rest.
        let _ = stream.set_write_timeout(Some(BRIEF));
        let Ok(message) = Message::read(Deadline::new(&*stream, BRIEF), false) else {
            continue;
        };
        let of = match message.head.request() {
            Some(("NOTIFY", at)) if at == transport => Some(Evented::AvTransport),
            Some(("NOTIFY", at)) if at == rendering => Some(Evented::RenderingControl),
            _ => None,
        };
        // Passed on before it's answered: once the renderer has the answer,
        // the session has the event.
        if let Some(of) = of
            && let Some(change) = last_change(&message)
            && !heard.send(Notice::Changed(of, clock.now(), change))
        {
            heard.replace(Notice::Missed, |_| true);
        }
        let status = if of.is_some() { 200 } else { 412 };
        let _ = http::respond(&stream, status, &[], &[]);
    }
}

/// What a renderer's events say, and the thread that hears them till this is
/// let go of.
struct Hearing {
    notices: Receiver<Notice>,
    stopper: Arc<Stopper>,
    thread: Option<JoinHandle<()>>,
}

impl Hearing {
    /// Hear what comes to `listener` for `callback`, from `addresses`.
    fn start(
        listener: TcpListener,
        callback: &str,
        addresses: Vec<IpAddr>,
        clock: Clock,
    ) -> io::Result<Self> {
        let (listener, stopper) = Listener::new(listener)?;
        let (heard, notices) = events();
        let base = Url::parse(callback).map(|url| url.path).unwrap_or_default();
        let thread = thread::Builder::new()
            .name("dlna events".into())
            .spawn(move || listen(listener, &base, &addresses, &clock, &heard))?;
        Ok(Self {
            notices,
            stopper,
            thread: Some(thread),
        })
    }
}

impl Drop for Hearing {
    fn drop(&mut self) {
        if self.stopper.stop()
            && let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            log::error!("dlna: the thread that hears events panicked");
        }
    }
}

/// A session with one renderer.
///
/// The session is a [`Stream`] of [`Event`]s. Its state is as of the last event
/// that you read, the last command, or the last [`poll`](Self::poll).
pub struct Session {
    device: Device,
    /// When its subscriptions are renewed, and when what it says was heard,
    /// go by it.
    clock: Clock,
    /// Where its events come, without the service's own part.
    callback: String,
    subscriptions: Vec<Subscription>,
    /// Its events, while a thread hears them.
    hearing: Option<Hearing>,
    kept: Kept,
    /// Whether it's polled often.
    often: bool,
    polls: u32,
    /// How many of the last polls it didn't answer.
    unanswered: u32,
}

impl Session {
    /// Starts a session with `device`, and subscribes to its events if it has
    /// them.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer cannot be reached, or if the thread
    /// that receives the events cannot start.
    pub fn connect(device: &Device) -> Result<Self> {
        Self::timed_by(device, Clock::system())
    }

    /// Starts a session in the same way as [`connect`](Self::connect), but
    /// measures time with `clock`.
    ///
    /// The clock controls when the session renews its subscriptions, and the
    /// times in [`Status`].
    ///
    /// # Errors
    ///
    /// Returns an error in the same cases as [`connect`](Self::connect).
    #[cfg(any(test, feature = "fake"))]
    pub fn connect_with_clock(device: &Device, clock: Clock) -> Result<Self> {
        Self::timed_by(device, clock)
    }

    fn timed_by(device: &Device, clock: Clock) -> Result<Self> {
        let control = Url::parse(&device.av_transport.control).ok_or_else(|| {
            Error::protocol(format!("a control URL {:?}", device.av_transport.control))
        })?;
        let reached = control.addresses()?;
        let remote = *reached
            .first()
            .ok_or_else(|| Error::protocol(format!("no address for {}", control.host)))?;
        let addresses: Vec<IpAddr> = (reached.iter()).map(|at| at.ip().to_canonical()).collect();
        // Events come to the address the renderer is reached from.
        let listener = TcpListener::bind(http::local_address_towards(remote)?)?;
        let callback = callback(listener.local_addr()?, &token());
        let hearing = Hearing::start(listener, &callback, addresses, clock.clone())?;
        let mut session = Self::unsubscribed(device.clone(), clock, callback);
        session.hearing = Some(hearing);
        let services = [
            (Evented::AvTransport, Some(&device.av_transport)),
            (Evented::RenderingControl, device.rendering_control.as_ref()),
        ];
        for (of, service) in services {
            let Some(events) = service.and_then(|service| service.events.as_deref()) else {
                continue;
            };
            match session.subscribe(of, events, soap::ANSWER) {
                Ok(subscription) => session.subscriptions.push(subscription),
                Err(err) => log::info!("dlna: no events from {}, polling: {err}", of.path()),
            }
        }
        Ok(session)
    }

    /// A session with `device` that hears none of its events yet.
    fn unsubscribed(device: Device, clock: Clock, callback: String) -> Self {
        Self {
            device,
            clock,
            callback,
            subscriptions: Vec::new(),
            hearing: None,
            kept: Kept::default(),
            often: false,
            polls: 0,
            unanswered: 0,
        }
    }

    fn rendering_control(&self) -> Result<&Service> {
        self.device
            .rendering_control
            .as_ref()
            .ok_or(Error::Unsupported("RenderingControl"))
    }

    fn call(
        &self,
        service: &Service,
        action: &str,
        args: &[(&str, &str)],
        timeout: Duration,
    ) -> Result<Answer> {
        if self.kept.ended.is_some() {
            return Err(Error::Ended);
        }
        let mut all = vec![("InstanceID", "0")];
        all.extend_from_slice(args);
        soap::call(service, action, &all, timeout)
    }

    /// Have it do `action`, with what its events say till it's done taken in:
    /// that's of before.
    fn tell(&mut self, action: &str, args: &[(&str, &str)]) -> Result<()> {
        let done = self.call(&self.device.av_transport, action, args, soap::ANSWER);
        self.catch_up();
        done.map(drop)
    }

    fn position_within(&self, timeout: Duration) -> Result<Position> {
        let answer = self.call(&self.device.av_transport, "GetPositionInfo", &[], timeout)?;
        Ok(Position {
            track_uri: answer
                .get("TrackURI")
                .filter(|uri| !uri.is_empty())
                .map(str::to_owned),
            position: answer.get("RelTime").and_then(media::seconds),
            duration: answer
                .get("TrackDuration")
                .and_then(media::seconds)
                .filter(|duration| *duration > 0.0),
        })
    }

    fn transport_state_within(&self, timeout: Duration) -> Result<TransportState> {
        let answer = self.call(&self.device.av_transport, "GetTransportInfo", &[], timeout)?;
        Ok(TransportState::parse(
            answer.get("CurrentTransportState").unwrap_or_default(),
        ))
    }

    /// Ask it its volume, and take that in.
    fn ask_volume(&mut self, timeout: Duration) -> Result<Volume> {
        let service = self.rendering_control()?;
        let master = [("Channel", "Master")];
        let level = self.call(service, "GetVolume", &master, timeout)?;
        let level: f32 = level
            .get("CurrentVolume")
            .and_then(|level| level.parse().ok())
            .ok_or_else(|| Error::protocol("GetVolume without the volume"))?;
        // Not every renderer has it.
        let muted = self
            .call(service, "GetMute", &master, timeout)
            .ok()
            .and_then(|muted| muted.get("CurrentMute").map(|it| it == "1" || it == "true"))
            .unwrap_or(false);
        let volume = Volume {
            level: (level / 100.0).clamp(0.0, 1.0),
            muted,
        };
        self.catch_up();
        self.kept.update_volume(|it| *it = volume);
        Ok(volume)
    }

    /// Returns the next event, or `None` if there is none now. This does not
    /// wait for one.
    ///
    /// The session as a [`Stream`] gives the same events, and wakes a task when
    /// the renderer sends another. Other news comes only from
    /// [`poll`](Self::poll).
    pub fn hear(&mut self) -> Option<Event> {
        match self.poll_event(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(event) => event,
            Poll::Pending => None,
        }
    }

    fn poll_event(&mut self, context: &mut Context<'_>) -> Poll<Option<Event>> {
        loop {
            if let Some(event) = self.kept.news.pop_front() {
                return Poll::Ready(Some(event));
            }
            if self.kept.ended.is_some() {
                return Poll::Ready(None);
            }
            let Some(hearing) = &mut self.hearing else {
                return Poll::Pending;
            };
            match ready!(Pin::new(&mut hearing.notices).poll_next(context)) {
                Some(notice) => self.kept.take(&notice, self.clock.now()),
                None => self.deafened(),
            }
        }
    }

    /// Take in what its events said by now, unless the session is over: how
    /// it was then stays.
    fn catch_up(&mut self) {
        while self.kept.ended.is_none()
            && let Some(hearing) = &mut self.hearing
        {
            match hearing.notices.try_recv() {
                Ok(notice) => self.kept.take(&notice, self.clock.now()),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => self.deafened(),
            }
        }
    }

    /// Nothing hears its events any more: what they'd say is asked instead.
    fn deafened(&mut self) {
        log::error!("dlna: hearing events stopped, polling");
        self.hearing = None;
    }

    /// Whether what `of` says comes as events.
    fn evented(&self, of: Evented) -> bool {
        self.hearing.is_some()
            && self.kept.heard.contains(&of)
            && (self.subscriptions.iter()).any(|subscription| subscription.of == of)
    }

    /// Asks the renderer for its position, and for what its events do not
    /// report. This also renews the subscriptions to the events.
    ///
    /// Call this about once a second. What changed comes as events. If the
    /// renderer does not answer three times in a row, the session ends.
    pub fn poll(&mut self) {
        self.catch_up();
        self.renew_due();
        self.ask();
        self.catch_up();
        // An event came as it was asked, and may be newer than the answer. One
        // that didn't answer isn't asked twice: that's one poll unanswered.
        if self.unanswered == 0 && self.needs_poll() {
            self.ask();
            self.catch_up();
        }
    }

    /// Returns `true` if the session needs a [`poll`](Self::poll) now, because
    /// of an event that you read.
    ///
    /// An event can report that the renderer plays, but not where. An event can
    /// also be older than the last answer of the renderer.
    pub fn needs_poll(&self) -> bool {
        self.kept.hurried && self.kept.ended.is_none()
    }

    /// Sets whether you poll the session often, such as ten times a second
    /// because a picture follows the sound of the renderer.
    ///
    /// Each request opens a new connection. If you poll often, the session
    /// therefore asks for the playback state only at every third poll.
    pub fn set_polled_often(&mut self, often: bool) {
        self.often = often;
    }

    /// Ask it, and see whether it's still there.
    fn ask(&mut self) {
        if self.kept.ended.is_some() {
            return;
        }
        match self.ask_once() {
            Ok(None) => self.unanswered = 0,
            Ok(Some(ended)) => self.kept.end(ended),
            Err(err) if err.is_unreachable() => {
                log::debug!("dlna: polling: {err}");
                self.unanswered += 1;
                if self.unanswered >= GONE_AFTER {
                    log::info!("dlna: the renderer stopped answering");
                    self.kept.end(Ended::Gone);
                }
            }
            Err(err) => {
                log::debug!("dlna: polling: {err}");
                self.unanswered = 0;
            }
        }
    }

    /// Ask what it's doing when that doesn't come as events, then where it
    /// is, and take in both at once: one that starts playing somewhere
    /// between the two isn't said to play where it was before. How the
    /// session ended, where that's what it says.
    fn ask_once(&mut self) -> Result<Option<Ended>> {
        let polls = self.polls;
        self.polls = polls.wrapping_add(1);
        self.kept.hurried = false;
        let doubted = self.kept.doubted.take();
        let is_known = self.evented(Evented::AvTransport)
            || (self.often && !polls.is_multiple_of(STATE_EVERY));
        let does = if doubted.is_none() && is_known {
            None
        } else {
            match self.transport_state_within(POLL_ANSWER) {
                Ok(does) => Some((does, self.clock.now())),
                Err(err) => {
                    // Still to be asked about.
                    self.kept.doubted = doubted;
                    return Err(err);
                }
            }
        };
        let asked = self.clock.now();
        let position = match self.position_within(POLL_ANSWER) {
            Ok(position) => position,
            Err(err) => {
                // One that can't say where it is plays all the same.
                if !err.is_unreachable() {
                    let nowhere = Position {
                        track_uri: None,
                        position: None,
                        duration: None,
                    };
                    self.kept.answered(doubted.as_ref(), does, (nowhere, asked));
                } else {
                    self.kept.doubted = doubted;
                }
                return Err(err);
            }
        };
        // Halfway between the asking and the answer.
        let heard = asked + self.clock.now().duration_since(asked) / 2;
        let suspected = std::mem::take(&mut self.kept.suspect);
        let suspect =
            suspected || (position.track_uri.as_deref()).is_some_and(|uri| self.kept.foreign(uri));
        if suspect && self.replaced() {
            return Ok(Some(Ended::Replaced));
        }
        (self.kept).answered(doubted.as_ref(), does, (position, heard));
        if polls.is_multiple_of(VOLUME_EVERY)
            && self.device.rendering_control.is_some()
            && !self.evented(Evented::RenderingControl)
            && let Err(err) = self.ask_volume(POLL_ANSWER)
        {
            log::debug!("dlna: volume: {err}");
        }
        Ok(None)
    }

    /// Whether something else gave it what it plays: what it's set to play,
    /// asked afresh, isn't ours. What it says it plays may lag behind what it
    /// was given, or be news from before a load.
    fn replaced(&self) -> bool {
        let current = self.call(&self.device.av_transport, "GetMediaInfo", &[], POLL_ANSWER);
        match current {
            Ok(media) => (self.kept).foreign(media.get("CurrentURI").unwrap_or_default()),
            Err(err) => {
                log::debug!("dlna: GetMediaInfo: {err}");
                false
            }
        }
    }

    fn subscribe(&self, of: Evented, events: &str, timeout: Duration) -> Result<Subscription> {
        let url = Url::parse(events)
            .ok_or_else(|| Error::protocol(format!("an event URL {events:?}")))?;
        let callback = format!("<{}/{}>", self.callback, of.path());
        let response = http::request(
            "SUBSCRIBE",
            &url,
            &[
                ("CALLBACK", &callback),
                ("NT", "upnp:event"),
                ("TIMEOUT", SUBSCRIBE_FOR),
            ],
            &[],
            timeout,
        )?;
        let status = response.head.status().unwrap_or_default();
        let sid = response
            .header("SID")
            .filter(|_| status == 200)
            .ok_or(Error::Http {
                request: "SUBSCRIBE".into(),
                status,
            })?;
        Ok(Subscription {
            of,
            sid: sid.to_owned(),
            renew_at: self.clock.now() + subscribed_for(response.header("TIMEOUT")) / 2,
            url,
        })
    }

    fn renew(&self, subscription: &mut Subscription) -> Result<()> {
        let response = http::request(
            "SUBSCRIBE",
            &subscription.url,
            &[("SID", &subscription.sid), ("TIMEOUT", SUBSCRIBE_FOR)],
            &[],
            POLL_ANSWER,
        )?;
        let status = response.head.status().unwrap_or_default();
        if status != 200 {
            return Err(Error::Http {
                request: "SUBSCRIBE".into(),
                status,
            });
        }
        if let Some(sid) = response.header("SID") {
            sid.clone_into(&mut subscription.sid);
        }
        subscription.renew_at = self.clock.now() + subscribed_for(response.header("TIMEOUT")) / 2;
        Ok(())
    }

    /// Renew the subscriptions about to run out; one that can't be, nor
    /// made again, is left to polling.
    fn renew_due(&mut self) {
        if self.kept.ended.is_some() {
            return;
        }
        let now = self.clock.now();
        for mut subscription in std::mem::take(&mut self.subscriptions) {
            let renewed = if subscription.renew_at <= now {
                self.renew(&mut subscription).or_else(|err| {
                    log::debug!("dlna: renewing: {err}");
                    let events = subscription.url.to_string();
                    self.subscribe(subscription.of, &events, POLL_ANSWER)
                        .map(|again| subscription = again)
                })
            } else {
                Ok(())
            };
            match renewed {
                Ok(()) => self.subscriptions.push(subscription),
                Err(err) => log::info!("dlna: no more events, polling: {err}"),
            }
        }
    }

    /// Sets the current media, without starting it. Call [`play`](Self::play)
    /// to start it.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer refuses, does not answer in time, or
    /// is gone.
    pub fn load(&mut self, media: &Media) -> Result<()> {
        self.catch_up();
        let given = self.kept.loaded.len();
        self.kept.loaded.push(media.url.trim().to_owned());
        self.set_uri(media)?;
        self.kept.taken = given;
        if given > 0 {
            self.kept.given_again(self.clock.now());
        }
        Ok(())
    }

    fn set_uri(&mut self, media: &Media) -> Result<()> {
        let didl = media.didl();
        let args = [
            ("CurrentURI", media.url.as_str()),
            ("CurrentURIMetaData", didl.as_str()),
        ];
        match self.tell("SetAVTransportURI", &args) {
            // Some won't take another while they play.
            Err(Error::Upnp {
                fault: Fault::TransitionNotAvailable | Fault::TransportLocked,
                ..
            }) => {
                if let Err(err) = self.tell("Stop", &[]) {
                    log::debug!("dlna: stopping to load: {err}");
                }
                self.tell("SetAVTransportURI", &args)
            }
            done => done,
        }
    }

    /// Sets the media to play after the current media. `None` removes it.
    ///
    /// When the renderer starts the next media, [`Status::url`] changes. Many
    /// renderers do not support this and refuse it.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer refuses, does not answer in time, or
    /// is gone.
    pub fn set_next(&mut self, next: Option<&Media>) -> Result<()> {
        self.catch_up();
        // Ours before it has it, as it may go on to it at once; and still
        // once it's called off, as it may have gone on to it by then.
        let given = next.map(|media| media.url.trim().to_owned());
        self.kept.loaded.extend(given);
        let didl = next.map(Media::didl).unwrap_or_default();
        let url = next.map_or("", |media| media.url.as_str());
        let args = [("NextURI", url), ("NextURIMetaData", didl.as_str())];
        self.tell("SetNextAVTransportURI", &args)
    }

    /// Starts or resumes playback.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer refuses, does not answer in time, or
    /// is gone.
    pub fn play(&mut self) -> Result<()> {
        self.catch_up();
        // Before it's told, as its event may come before its answer.
        self.kept.tells_to_play(self.clock.now());
        self.tell("Play", &[("Speed", "1")])?;
        if self.kept.status.state == TransportState::Paused {
            (self.kept).took(TransportState::Transitioning, self.clock.now());
        }
        Ok(())
    }

    /// Pauses playback.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer refuses, does not answer in time, or
    /// is gone.
    pub fn pause(&mut self) -> Result<()> {
        self.tell("Pause", &[])?;
        self.kept.tells(self.clock.now());
        if self.kept.status.state != TransportState::Paused {
            (self.kept).took(TransportState::Paused, self.clock.now());
        }
        Ok(())
    }

    /// Moves to `position`, in seconds. The value is changed to a whole
    /// second.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer refuses, does not answer in time, or
    /// is gone.
    pub fn seek(&mut self, position: f64) -> Result<()> {
        let target = media::clock(position);
        let mut seek = |unit| self.tell("Seek", &[("Unit", unit), ("Target", &target)]);
        match seek("REL_TIME") {
            Err(Error::Upnp {
                fault: Fault::SeekModeNotSupported,
                ..
            }) => seek("ABS_TIME"),
            done => done,
        }
    }

    /// Asks for the current position.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer refuses, does not answer in time, or
    /// is gone.
    pub fn position(&self) -> Result<Position> {
        self.position_within(soap::ANSWER)
    }

    /// Asks for the current playback state.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer refuses, does not answer in time, or
    /// is gone.
    pub fn transport_state(&self) -> Result<TransportState> {
        self.transport_state_within(soap::ANSWER)
    }

    /// Returns the last known status, without a request.
    pub fn status(&self) -> &Status {
        &self.kept.status
    }

    /// Asks for the current volume.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer has no volume control, refuses, or
    /// does not answer in time.
    pub fn volume(&mut self) -> Result<Volume> {
        self.ask_volume(soap::ANSWER)
    }

    /// Changes the volume, from 0.0 to 1.0.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer has no volume control, refuses, or
    /// does not answer in time.
    pub fn set_volume(&mut self, level: f32) -> Result<()> {
        let level = level.clamp(0.0, 1.0);
        let percent = ((level * 100.0).round() as u32).to_string();
        self.set_sound("SetVolume", ("DesiredVolume", &percent))?;
        self.kept.update_volume(|volume| volume.level = level);
        Ok(())
    }

    /// Have it do `action` to its sound, by `arg`. What its events say of
    /// that till it's done is of before.
    fn set_sound(&mut self, action: &str, arg: (&str, &str)) -> Result<()> {
        let service = self.rendering_control()?;
        let done = self.call(service, action, &[("Channel", "Master"), arg], soap::ANSWER);
        self.catch_up();
        done.map(drop)
    }

    /// Mutes or unmutes the renderer.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer has no volume control, refuses, or
    /// does not answer in time.
    pub fn set_muted(&mut self, muted: bool) -> Result<()> {
        self.set_sound("SetMute", ("DesiredMute", if muted { "1" } else { "0" }))?;
        self.kept.update_volume(|volume| volume.muted = muted);
        Ok(())
    }

    /// Stops playback and ends the session.
    pub fn stop(mut self) {
        if let Err(err) = self.tell("Stop", &[]) {
            log::debug!("dlna: stop: {err}");
        }
        // Dropped: unsubscribed, and its events heard no more.
    }
}

impl Stream for Session {
    type Item = Event;

    fn poll_next(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Option<Event>> {
        self.get_mut().poll_event(context)
    }
}

impl Drop for Session {
    /// Leave the renderer as it is, unsubscribed.
    fn drop(&mut self) {
        // One gone can't be told.
        if self.kept.ended == Some(Ended::Gone) {
            return;
        }
        for subscription in &self.subscriptions {
            let gone = http::request(
                "UNSUBSCRIBE",
                &subscription.url,
                &[("SID", &subscription.sid)],
                &[],
                BRIEF,
            );
            if let Err(err) = gone {
                log::debug!("dlna: unsubscribing: {err}");
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/session_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/session.rs"]
mod tests;
