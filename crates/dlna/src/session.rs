//! A session with a renderer.
//!
//! Each command is a request that waits for its answer. The session learns the
//! state of the renderer in two ways. It subscribes to events, and it also
//! asks for the position once a second. If the renderer stops answering, the
//! session ends. All changes go to a channel.

use std::io;
use std::net::{IpAddr, SocketAddr, TcpListener};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

use network::clock::{self, Clock};
use network::events::{Events, Receiver};
use network::listening::{Listener, Stopper};
use network::lock;
use threads::Runs;

use crate::device::{Device, Service};
use crate::error::{Error, Result};
use crate::http::{self, Deadline, Message, Url};
use crate::media::{self, Media, Position, Status, TransportState, Volume};
use crate::soap::{self, Answer, Fault};
use crate::xml::Element;

/// How often to ask where it is, on the session's clock, and how long it
/// has to say, on the system's: a test that holds an answer lets it go
/// within that.
pub(crate) const POLL: Duration = Duration::from_secs(1);
const POLL_ANSWER: Duration = Duration::from_secs(3);
/// How many polls in a row may go unanswered before it's taken to be gone.
pub(crate) const GONE_AFTER: u32 = 3;
/// Without events for the volume, how many polls go between asking it.
const VOLUME_EVERY: u32 = 5;
/// Polled more often than `POLL`, as for a picture following its sound,
/// how many polls go between asking what it's doing, without events for
/// it; where it is is asked each time. Each is a connection of its own.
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

#[derive(Default)]
struct State {
    status: Status,
    volume: Option<Volume>,
    /// The URLs given it here, so what it plays can be told from what
    /// something else gave it.
    loaded: Vec<String>,
    /// Where among those what it last took to play is: it has nothing from
    /// before that to play any more, unless it's there again since.
    taken: usize,
    /// Counts what it was sent from here, loads and seeks, begun and
    /// ended, and those under way, so an answer can be known to be from
    /// before one or during one.
    sends: u64,
    sending: u32,
    /// Where it said it was may be from before it was sent somewhere: it's
    /// asked again once nothing is under way.
    unplaced: bool,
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
    /// How many times what it does was heard other than by asking, by an
    /// event or as it took what it was told, so that one that comes as it's
    /// asked is known of.
    told: u64,
    subscriptions: Vec<Subscription>,
    /// The services an event has come from. One subscribed to is asked
    /// still until one does: its events may never reach us, as when a
    /// firewall stops them.
    heard: Vec<Evented>,
    /// How often it's asked where it is, where that's not every `POLL`.
    poll_every: Option<Duration>,
    /// Whether a thread hears its events, and whether one asks it where
    /// it is.
    hears: Runs,
    polls: Runs,
    /// How it came to its end, once it has: what's heard of it from then
    /// on changes nothing (`Inner::live`), and it's asked nothing more.
    over: Option<Over>,
    /// Wakes the polling thread, which stops once it's gone.
    polling: Option<clock::Sender<()>>,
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

/// How a session came to its end.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Over {
    /// By our hand, which isn't news.
    Closed,
    /// By itself, which is told.
    Ended(Ended),
}

impl State {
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

    /// Have it asked where it is at once.
    fn wake(&self) {
        wake(self.polling.as_ref());
    }

    /// An event said it's doing `event`: whether that's to be asked about,
    /// as it said something else when asked, which may be newer. Once it was
    /// given something again, that it stopped or plays always is, as it does
    /// both each time and may say so late. But that it plays what it was
    /// told to last is news, though that may be over once it's asked; not
    /// where it's of what it was given `before` that.
    fn doubts(&mut self, event: &TransportState, before: bool) -> bool {
        self.told += 1;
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
}

/// Wake the thread that hears `polling`, if one does.
fn wake(polling: Option<&clock::Sender<()>>) {
    if let Some(polling) = polling {
        let _ = polling.send(());
    }
}

struct Inner {
    device: Device,
    state: Mutex<State>,
    events: Events<Event>,
    /// Where its events come, without the service's own part.
    callback: String,
    /// When it's asked where it is, and when what it says was heard, go by
    /// it.
    clock: Clock,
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

impl Inner {
    fn state(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Its state, for what's heard of it to change, unless it's over: how
    /// it was then stays, whatever is heard late.
    fn live(&self) -> Option<MutexGuard<'_, State>> {
        Some(self.state()).filter(|state| state.over.is_none())
    }

    /// The time now, on the session's clock.
    fn now(&self) -> Instant {
        self.clock.now()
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
        if self.live().is_none() {
            return Err(Error::Ended);
        }
        let mut all = vec![("InstanceID", "0")];
        all.extend_from_slice(args);
        soap::call(service, action, &all, timeout)
    }

    fn transport(&self, action: &str, args: &[(&str, &str)]) -> Result<Answer> {
        self.call(&self.device.av_transport, action, args, soap::ANSWER)
    }

    fn position(&self, timeout: Duration) -> Result<Position> {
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

    fn transport_state(&self, timeout: Duration) -> Result<TransportState> {
        let answer = self.call(&self.device.av_transport, "GetTransportInfo", &[], timeout)?;
        Ok(TransportState::parse(
            answer.get("CurrentTransportState").unwrap_or_default(),
        ))
    }

    fn volume(&self, timeout: Duration) -> Result<Volume> {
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
        Ok(Volume {
            level: (level / 100.0).clamp(0.0, 1.0),
            muted,
        })
    }

    /// Change what it's doing, telling of it if that's news.
    fn update(&self, change: impl FnOnce(&mut Status)) {
        if let Some(mut state) = self.live() {
            self.update_in(&mut state, change);
        }
    }

    /// As `update`, in its `state`.
    fn update_in(&self, state: &mut State, change: impl FnOnce(&mut Status)) {
        let before = state.status.clone();
        change(&mut state.status);
        if state.status != before {
            self.events.send(Event::Status(state.status.clone()));
        }
    }

    /// It took what it was told, so it does `now`, where that `changes`
    /// what it was heard doing. Its events of what it did till then may
    /// still come, and some take it and don't do it, so it's asked on the
    /// next poll.
    fn took(&self, now: TransportState, changes: impl FnOnce(&TransportState) -> bool) {
        if let Some(mut state) = self.live()
            && changes(&state.status.state)
        {
            self.does_since(&mut state, now);
        }
    }

    /// It took something to play, given something before: what it was heard
    /// doing was with that. If it played, it's to get going again, till
    /// it's heard what it does.
    fn given_again(&self) {
        let Some(mut state) = self.live() else {
            return;
        };
        state.tells(self.now());
        let now = match state.status.state.clone() {
            TransportState::Playing => TransportState::Transitioning,
            does => does,
        };
        self.does_since(&mut state, now);
    }

    /// It does `now`, in its `state`, since it took what it was told: an
    /// answer on its way is from before, and it's asked on the next poll. It
    /// has something to play, so it can't answer that it hasn't: whatever it
    /// answers, no event has said that yet.
    fn does_since(&self, state: &mut State, now: TransportState) {
        state.told += 1;
        state.asked = true;
        state.doubted = Some(TransportState::NoMedia);
        let at = self.now();
        self.update_in(state, |status| {
            status.doing(now, at);
        });
    }

    /// Change its volume, telling of it if that's news.
    fn update_volume(&self, change: impl FnOnce(&mut Volume)) {
        if let Some(mut state) = self.live() {
            self.update_volume_in(&mut state, change);
        }
    }

    /// As `update_volume`, in its `state`.
    fn update_volume_in(&self, state: &mut State, change: impl FnOnce(&mut Volume)) {
        let mut volume = state.volume.unwrap_or(Volume {
            level: 0.0,
            muted: false,
        });
        change(&mut volume);
        if state.volume != Some(volume) {
            state.volume = Some(volume);
            self.events.send(Event::Volume(volume));
        }
    }

    /// Where sends are: none while one is under way.
    fn mark(&self) -> Option<u64> {
        let state = self.state();
        (state.sending == 0).then_some(state.sends)
    }

    /// Send it somewhere with `send`, counted.
    fn send<T>(&self, send: impl FnOnce() -> T) -> T {
        {
            let mut state = self.state();
            state.sends += 1;
            state.sending += 1;
        }
        let sent = send();
        let mut state = self.state();
        state.sending -= 1;
        state.sends += 1;
        self.place_again(&mut state);
        sent
    }

    /// Have it asked again where it is, at once, if it's `unplaced`, and
    /// it isn't being sent somewhere.
    fn place_again(&self, state: &mut State) {
        if state.sending == 0 && std::mem::take(&mut state.unplaced) {
            state.wake();
        }
    }

    /// Whether something else gave it what it plays: what it's set to play,
    /// asked afresh, isn't ours, with nothing sent from here in between.
    /// What it says it plays may lag behind what it was given, or be news
    /// from before a load.
    fn replaced(&self) -> bool {
        let Some(mark) = self.mark() else {
            return false;
        };
        let current = self.call(&self.device.av_transport, "GetMediaInfo", &[], POLL_ANSWER);
        match current {
            Ok(media) => {
                self.state()
                    .foreign(media.get("CurrentURI").unwrap_or_default())
                    && self.mark() == Some(mark)
            }
            Err(err) => {
                log::debug!("dlna: GetMediaInfo: {err}");
                false
            }
        }
    }

    fn evented(&self, of: Evented) -> bool {
        let state = self.state();
        state.hears.any()
            && state.heard.contains(&of)
            && state
                .subscriptions
                .iter()
                .any(|subscription| subscription.of == of)
    }

    /// Where it says it is, `asked` now, and when it was there: halfway
    /// between the asking and the answer.
    fn position_heard(&self, asked: Instant, timeout: Duration) -> Result<(Position, Instant)> {
        let position = self.position(timeout)?;
        Ok((position, asked + self.now().duration_since(asked) / 2))
    }

    /// Ask what it's doing when that doesn't come as events, then where it
    /// is: one that starts playing somewhere between the two isn't said to
    /// play where it was before. What it does, heard otherwise till both
    /// are answered, may be newer than the answer. Where it is, asked
    /// before it was sent somewhere or while it was, may be where it was.
    fn poll(&self, polls: u32) -> Result<Option<Ended>> {
        let mark = self.mark();
        let (doubted, told, often) = {
            let mut state = self.state();
            let often = state.poll_every.is_some_and(|every| every < POLL);
            (state.doubted.take(), state.told, often)
        };
        let answer = if doubted.is_none()
            && (self.evented(Evented::AvTransport) || (often && !polls.is_multiple_of(STATE_EVERY)))
        {
            None
        } else {
            match self.transport_state(POLL_ANSWER) {
                Ok(answer) => Some((answer, self.now())),
                Err(err) => {
                    // Still to be asked about.
                    let mut state = self.state();
                    state.doubted = state.doubted.take().or(doubted);
                    return Err(err);
                }
            }
        };
        let played = |status: &Status| (status.url.clone(), status.url_at);
        let before = played(&self.state().status);
        let asked = self.now();
        let (position, heard) = match self.position_heard(asked, POLL_ANSWER) {
            Ok(heard) => heard,
            Err(err) => {
                // One that can't say where it is plays all the same.
                if !err.is_unreachable() {
                    self.update(|status| status.heard_at(None, asked));
                }
                return Err(err);
            }
        };
        let since_sent = mark.is_some() && self.mark() == mark;
        let suspected = std::mem::take(&mut self.state().suspect);
        let suspect = suspected
            || position
                .track_uri
                .as_deref()
                .is_some_and(|uri| self.state().foreign(uri));
        if suspect && self.replaced() {
            return Ok(Some(Ended::Replaced));
        }
        let Some(mut state) = self.live() else {
            return Ok(None);
        };
        let playing = (position.track_uri.as_deref()).and_then(|uri| state.ours(uri));
        if !since_sent {
            state.unplaced = true;
            self.place_again(&mut state);
        }
        let answer =
            answer.filter(|(answer, _)| self.answered(&mut state, answer, doubted.as_ref(), told));
        self.update_in(&mut state, |status| {
            if let Some((answer, at)) = answer {
                status.doing(answer, at);
            }
            // It was given something meanwhile, or an event said that it
            // went on: the answer may be of what it played before.
            if !since_sent || played(status) != before {
                return;
            }
            if let Some(url) = playing {
                status.playing(&url, heard);
            }
            // It began what it does since it was asked: it may have
            // answered before, and be somewhere else now.
            let began_since = status.state_at > Some(asked);
            let heard_there = if began_since { asked } else { heard };
            status.heard_at(position.position, heard_there);
            if position.duration.is_some() {
                status.duration = position.duration;
            }
        });
        drop(state);
        if polls.is_multiple_of(VOLUME_EVERY)
            && self.device.rendering_control.is_some()
            && !self.evented(Evented::RenderingControl)
        {
            match self.volume(POLL_ANSWER) {
                Ok(volume) => self.update_volume(|it| *it = volume),
                Err(err) => log::debug!("dlna: volume: {err}"),
            }
        }
        Ok(None)
    }

    /// Whether its `answer` is taken for what it does: asked as that was
    /// heard otherwise `told` times, for what an event said, `doubted`, if
    /// one was. Not where it was heard since, which may be newer than the
    /// answer: it's asked again, at once unless that's to be on the next
    /// poll already, as where it took what it was told since, which it may
    /// be yet to do.
    fn answered(
        &self,
        state: &mut State,
        answer: &TransportState,
        doubted: Option<&TransportState>,
        told: u64,
    ) -> bool {
        if state.told == told {
            // As the event said: its events have caught up.
            state.asked = doubted != Some(answer);
            return true;
        }
        state.asked = true;
        if state.doubted.is_none() {
            state.doubted = Some(state.status.state.clone());
            state.wake();
        }
        false
    }

    /// An event's LastChange, from `of`, taken in its `state`.
    fn changed(&self, state: &mut State, of: Evented, last_change: &Element) {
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
                // Asked about on the next poll rather than here, as the
                // renderer may be waiting to send this thread another event.
                state.suspect |= uri.is_some_and(|uri| state.foreign(uri));
                let playing = uri.and_then(|uri| state.ours(uri));
                let before = (playing.as_ref()).is_some_and(|url| state.is_before(url));
                let does = value("TransportState").map(TransportState::parse);
                let doubted = (does.as_ref()).is_some_and(|does| state.doubts(does, before));
                if doubted || before {
                    return state.wake();
                }
                let duration = value("CurrentTrackDuration")
                    .or(value("CurrentMediaDuration"))
                    .and_then(media::seconds)
                    .filter(|duration| *duration > 0.0);
                let position = value("RelativeTimePosition").and_then(media::seconds);
                let now = self.now();
                let polling = state.polling.clone();
                self.update_in(state, |status| {
                    if let Some(url) = playing {
                        status.playing(&url, now);
                    }
                    // Asked where it is now, which events seldom say: by the
                    // time that it plays is heard of, it's being asked.
                    if does.is_some_and(|does| status.doing(does, now)) {
                        wake(polling.as_ref());
                    }
                    if duration.is_some() {
                        status.duration = duration;
                    }
                    if position.is_some() {
                        status.heard_at(position, now);
                    }
                });
            }
            Evented::RenderingControl => {
                let level = value("Volume").and_then(|level| level.parse::<f32>().ok());
                let muted = value("Mute").map(|muted| muted == "1" || muted == "true");
                if level.is_some() || muted.is_some() {
                    self.update_volume_in(state, |volume| {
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

    /// A NOTIFY from the renderer, taken in one step, unless the session
    /// is over.
    fn event(&self, of: Evented, message: &Message) {
        let Ok(body) = Element::parse(&message.text()) else {
            return;
        };
        let Some(last_change) = body
            .children("property")
            .find_map(|property| property.child("LastChange"))
        else {
            return;
        };
        let last_change = Element::parse(last_change.text());
        let Some(mut state) = self.live() else {
            return;
        };
        if !state.heard.contains(&of) {
            state.heard.push(of);
        }
        match last_change {
            Ok(last_change) => self.changed(&mut state, of, &last_change),
            Err(err) => log::debug!("dlna: an event's LastChange: {err}"),
        }
    }

    fn subscribe(&self, of: Evented, events: &str) -> Result<Subscription> {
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
            soap::ANSWER,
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
            renew_at: self.now() + subscribed_for(response.header("TIMEOUT")) / 2,
            url,
        })
    }

    fn renew(&self, subscription: &mut Subscription) -> Result<()> {
        let response = http::request(
            "SUBSCRIBE",
            &subscription.url,
            &[("SID", &subscription.sid), ("TIMEOUT", SUBSCRIBE_FOR)],
            &[],
            soap::ANSWER,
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
        subscription.renew_at = self.now() + subscribed_for(response.header("TIMEOUT")) / 2;
        Ok(())
    }

    /// Renew the subscriptions about to run out; one that can't be, nor
    /// made again, is left to polling.
    fn renew_due(&self) {
        let now = self.now();
        let due: Vec<Subscription> = {
            let mut state = self.state();
            let (due, rest) = std::mem::take(&mut state.subscriptions)
                .into_iter()
                .partition(|subscription| subscription.renew_at <= now);
            state.subscriptions = rest;
            due
        };
        for mut subscription in due {
            {
                let mut state = self.state();
                if state.over.is_some() {
                    // Left for the session's end to end.
                    state.subscriptions.push(subscription);
                    continue;
                }
            }
            let renewed = self.renew(&mut subscription).or_else(|err| {
                log::debug!("dlna: renewing: {err}");
                let events = subscription.url.to_string();
                self.subscribe(subscription.of, &events)
                    .map(|again| subscription = again)
            });
            match renewed {
                Ok(()) => self.state().subscriptions.push(subscription),
                Err(err) => log::info!("dlna: no more events, polling: {err}"),
            }
        }
    }

    fn unsubscribe(&self) {
        let subscriptions = std::mem::take(&mut self.state().subscriptions);
        for subscription in subscriptions {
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

    /// Hear its events from `listener` on a thread of its own, from its
    /// `addresses` alone.
    fn start_hearing(
        self: &Arc<Self>,
        listener: Listener,
        addresses: Vec<IpAddr>,
    ) -> io::Result<JoinHandle<()>> {
        let (inner, over) = (Arc::clone(self), Arc::clone(self));
        self.state().hears.start(
            "dlna events".into(),
            move || listen(&inner, listener, &addresses),
            // Nothing hears them now: what they'd say is asked instead.
            move |ended| {
                over.state().hears.end(&ended);
                if let Err(said) = ended.how() {
                    log::error!("dlna: hearing events stopped: {said}");
                }
            },
        )
    }

    /// Ask it where it is on a thread of its own, woken by `wake`.
    fn start_polling(self: &Arc<Self>, wake: clock::Receiver<()>) -> io::Result<JoinHandle<()>> {
        let (inner, over) = (Arc::clone(self), Arc::clone(self));
        self.state().polls.start(
            "dlna poll".into(),
            move || poll(&inner, &wake),
            move |ended| over.polled(ended),
        )
    }

    /// Nothing asks where it is any more: the session is over, where it
    /// isn't by our hand already.
    fn polled(&self, ended: threads::Ended<Option<Ended>>) {
        let mut state = self.state();
        state.polls.end(&ended);
        let why = ended.how().unwrap_or_else(|said| {
            log::error!("dlna: polling stopped: {said}");
            Some(Ended::Gone)
        });
        if let Some(why) = why
            && state.over.is_none()
        {
            state.over = Some(Over::Ended(why));
            log::info!("dlna: the session ended: {why:?}");
            // However much it said that isn't read yet.
            self.events.last(Event::Ended(why));
        }
    }
}

/// Take the renderer's events, from its `addresses` alone, until
/// `listener` is told to stop. What comes from elsewhere is left unread:
/// its state is still asked for then, as no event of its own has come.
fn listen(inner: &Inner, mut listener: Listener, addresses: &[IpAddr]) {
    let base = Url::parse(&inner.callback)
        .map(|url| url.path)
        .unwrap_or_default();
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
        let status = if of.is_some() { 200 } else { 412 };
        let _ = http::respond(&stream, status, &[], &[]);
        drop(stream);
        if let Some(of) = of {
            inner.event(of, &message);
        }
    }
}

/// Ask where it is every `POLL` on the session's clock, or as often as
/// asked, and at once when woken, until the waker goes or the session's
/// over: how it ended, where what it says or doesn't is its end.
fn poll(inner: &Inner, wake: &clock::Receiver<()>) -> Option<Ended> {
    let mut unanswered = 0;
    for polls in 0u32.. {
        let every = inner.state().poll_every.unwrap_or(POLL);
        match wake.recv_within(every) {
            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return None,
        }
        drop(inner.live()?);
        inner.renew_due();
        match inner.poll(polls) {
            Ok(None) => unanswered = 0,
            Ok(ended @ Some(_)) => return ended,
            Err(err) if err.is_unreachable() => {
                log::debug!("dlna: polling: {err}");
                unanswered += 1;
                if unanswered >= GONE_AFTER {
                    log::info!("dlna: the renderer stopped answering");
                    return Some(Ended::Gone);
                }
            }
            Err(err) => {
                log::debug!("dlna: polling: {err}");
                unanswered = 0;
            }
        }
    }
    None
}

/// A session with one renderer.
pub struct Session {
    inner: Arc<Inner>,
    closing: Arc<Stopper>,
    listener: Option<JoinHandle<()>>,
    poller: Option<JoinHandle<()>>,
}

impl Session {
    /// Starts a session with `device`.
    ///
    /// The session subscribes to events if the renderer has them, and starts
    /// to ask for the position.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer cannot be reached, or if a thread
    /// cannot start.
    pub fn connect(device: &Device) -> Result<(Self, Receiver<Event>)> {
        Self::timed_by(device, Clock::system())
    }

    /// Starts a session in the same way as [`connect`](Self::connect), but
    /// measures time with `clock`.
    ///
    /// The clock controls when the session asks for the position, when it
    /// renews its subscriptions, and the times in [`Status`].
    ///
    /// # Errors
    ///
    /// Returns an error in the same cases as [`connect`](Self::connect).
    #[cfg(any(test, feature = "fake"))]
    pub fn connect_with_clock(device: &Device, clock: Clock) -> Result<(Self, Receiver<Event>)> {
        Self::timed_by(device, clock)
    }

    fn timed_by(device: &Device, clock: Clock) -> Result<(Self, Receiver<Event>)> {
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
        let listening = listener.local_addr()?;
        let (listener, closing) = Listener::new(listener)?;
        let (events, receiver) = network::events::events();
        let (polling, wake) = clock::channel(&clock);
        let inner = Arc::new(Inner {
            device: device.clone(),
            state: Mutex::new(State {
                polling: Some(polling),
                ..State::default()
            }),
            events,
            callback: callback(listening, &token()),
            clock,
        });
        let listener = inner.start_hearing(listener, addresses)?;
        let services = [
            (Evented::AvTransport, Some(&device.av_transport)),
            (Evented::RenderingControl, device.rendering_control.as_ref()),
        ];
        for (of, service) in services {
            let Some(events) = service.and_then(|service| service.events.as_deref()) else {
                continue;
            };
            match inner.subscribe(of, events) {
                Ok(subscription) => inner.state().subscriptions.push(subscription),
                Err(err) => log::info!("dlna: no events from {}, polling: {err}", of.path()),
            }
        }
        let poller = match inner.start_polling(wake) {
            Ok(poller) => poller,
            Err(err) => {
                if closing.stop() {
                    let _ = listener.join();
                }
                inner.unsubscribe();
                return Err(err.into());
            }
        };
        Ok((
            Self {
                inner,
                closing,
                listener: Some(listener),
                poller: Some(poller),
            },
            receiver,
        ))
    }

    /// Asks for the position now, and then again after each interval `every`.
    ///
    /// Use a short interval if a picture must follow the sound of the
    /// renderer. `None` restores the default of one second.
    pub fn poll_every(&self, every: Option<Duration>) {
        let every = every.map(|every| every.max(Duration::from_millis(10)));
        let mut state = self.inner.state();
        state.poll_every = every;
        state.wake();
    }

    /// Sets the current media, without starting it. Call [`play`](Self::play)
    /// to start it.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer refuses, does not answer in time, or
    /// is gone.
    pub fn load(&self, media: &Media) -> Result<()> {
        let given = {
            let mut state = self.inner.state();
            state.loaded.push(media.url.trim().to_owned());
            state.loaded.len() - 1
        };
        self.inner.send(|| self.set_uri(media))?;
        self.inner.state().taken = given;
        if given > 0 {
            self.inner.given_again();
        }
        Ok(())
    }

    fn set_uri(&self, media: &Media) -> Result<()> {
        let didl = media.didl();
        let args = [
            ("CurrentURI", media.url.as_str()),
            ("CurrentURIMetaData", didl.as_str()),
        ];
        match self.inner.transport("SetAVTransportURI", &args) {
            // Some won't take another while they play.
            Err(Error::Upnp {
                fault: Fault::TransitionNotAvailable | Fault::TransportLocked,
                ..
            }) => {
                if let Err(err) = self.inner.transport("Stop", &[]) {
                    log::debug!("dlna: stopping to load: {err}");
                }
                self.inner.transport("SetAVTransportURI", &args).map(drop)
            }
            done => done.map(drop),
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
    pub fn set_next(&self, next: Option<&Media>) -> Result<()> {
        // Ours before it has it, as it may go on to it at once; and still
        // once it's called off, as it may have gone on to it by then.
        let given = next.map(|media| media.url.trim().to_owned());
        self.inner.state().loaded.extend(given);
        let didl = next.map(Media::didl).unwrap_or_default();
        let url = next.map_or("", |media| media.url.as_str());
        let args = [("NextURI", url), ("NextURIMetaData", didl.as_str())];
        self.inner
            .transport("SetNextAVTransportURI", &args)
            .map(drop)
    }

    /// Starts or resumes playback.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer refuses, does not answer in time, or
    /// is gone.
    pub fn play(&self) -> Result<()> {
        // Before it's told, as its event may come before its answer.
        self.inner.state().tells_to_play(self.inner.now());
        self.inner.transport("Play", &[("Speed", "1")])?;
        self.inner.took(TransportState::Transitioning, |was| {
            *was == TransportState::Paused
        });
        Ok(())
    }

    /// Pauses playback.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer refuses, does not answer in time, or
    /// is gone.
    pub fn pause(&self) -> Result<()> {
        self.inner.transport("Pause", &[])?;
        self.inner.state().tells(self.inner.now());
        self.inner
            .took(TransportState::Paused, |was| *was != TransportState::Paused);
        Ok(())
    }

    /// Moves to `position`, in seconds. The value is changed to a whole
    /// second.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer refuses, does not answer in time, or
    /// is gone.
    pub fn seek(&self, position: f64) -> Result<()> {
        let target = media::clock(position);
        let seek = |unit| {
            self.inner
                .transport("Seek", &[("Unit", unit), ("Target", &target)])
                .map(drop)
        };
        self.inner.send(|| match seek("REL_TIME") {
            Err(Error::Upnp {
                fault: Fault::SeekModeNotSupported,
                ..
            }) => seek("ABS_TIME"),
            done => done,
        })
    }

    /// Asks for the current position.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer refuses, does not answer in time, or
    /// is gone.
    pub fn position(&self) -> Result<Position> {
        self.inner.position(soap::ANSWER)
    }

    /// Asks for the current playback state.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer refuses, does not answer in time, or
    /// is gone.
    pub fn transport_state(&self) -> Result<TransportState> {
        self.inner.transport_state(soap::ANSWER)
    }

    /// Returns the last known status, without a request.
    pub fn status(&self) -> Status {
        self.inner.state().status.clone()
    }

    /// Asks for the current volume.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer has no volume control, refuses, or
    /// does not answer in time.
    pub fn volume(&self) -> Result<Volume> {
        let volume = self.inner.volume(soap::ANSWER)?;
        self.inner.update_volume(|it| *it = volume);
        Ok(volume)
    }

    /// Changes the volume, from 0.0 to 1.0.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer has no volume control, refuses, or
    /// does not answer in time.
    pub fn set_volume(&self, level: f32) -> Result<()> {
        let level = level.clamp(0.0, 1.0);
        let percent = ((level * 100.0).round() as u32).to_string();
        self.inner.call(
            self.inner.rendering_control()?,
            "SetVolume",
            &[("Channel", "Master"), ("DesiredVolume", &percent)],
            soap::ANSWER,
        )?;
        self.inner.update_volume(|volume| volume.level = level);
        Ok(())
    }

    /// Mutes or unmutes the renderer.
    ///
    /// # Errors
    ///
    /// Returns an error if the renderer has no volume control, refuses, or
    /// does not answer in time.
    pub fn set_muted(&self, muted: bool) -> Result<()> {
        self.inner.call(
            self.inner.rendering_control()?,
            "SetMute",
            &[
                ("Channel", "Master"),
                ("DesiredMute", if muted { "1" } else { "0" }),
            ],
            soap::ANSWER,
        )?;
        self.inner.update_volume(|volume| volume.muted = muted);
        Ok(())
    }

    /// Stops playback and ends the session.
    pub fn stop(self) {
        if let Err(err) = self.inner.transport("Stop", &[]) {
            log::debug!("dlna: stop: {err}");
        }
        // Dropped: unsubscribed, and the threads joined.
    }
}

impl Drop for Session {
    /// Leave the renderer as it is, unsubscribed.
    fn drop(&mut self) {
        {
            let mut state = self.inner.state();
            state.over.get_or_insert(Over::Closed);
            state.polling = None;
        }
        let woken = self.closing.stop();
        // A renewal under way puts its subscription back when answered, so
        // the polling thread is done before they're ended.
        if let Some(poller) = self.poller.take() {
            let _ = poller.join();
        }
        // One gone can't be told.
        if self.inner.state().over != Some(Over::Ended(Ended::Gone)) {
            self.inner.unsubscribe();
        }
        if let Some(listener) = self.listener.take()
            && woken
        {
            let _ = listener.join();
        }
    }
}

#[cfg(test)]
#[path = "tests/session_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/session.rs"]
mod tests;
