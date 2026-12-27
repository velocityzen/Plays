//! Cues, which report once that a block reached a time or a frame.
//!
//! The name of a cue holds the block and the place, such as
//! `block.3fa9c2d1.position@120.5s` or `block.intro.position@345f`. The name
//! is also the type of the event. The payload is the same as that of
//! `block.playback.position`. Only the listener that set the cue hears the
//! event.
//!
//! # Places
//!
//! - `…@120.5s` and `…@345f` are a time in seconds, and the number of a frame,
//!   from 0.
//! - `…@end`, `…@-5s` and `…@-120f` count back from the end of the file. The
//!   last frame is `end` or `-1f`.
//! - `…@+10s` and `…@+300f` are an amount to play from the position at which
//!   the cue was set. Only what the block plays counts. What a seek, a step or
//!   a loop skips does not count.
//!
//! # When a block reaches a place
//!
//! A block reaches a place when it plays up to it or past it. It also reaches
//! a place when it lands on it, within the length of one frame. It lands
//! somewhere after a seek, a step, a new loop, or when another file opens. A
//! landing past the place does not count.
//!
//! A block that is already past the place when the cue is set must first go
//! back, for example by a loop or a seek.
//!
//! A block checks its cues as it ticks ([`see`]). A cue is removed after its
//! event was sent, when its listener stops, or when its block closes.

use std::cmp::Ordering;
use std::sync::Arc;

use futures::channel::mpsc::UnboundedSender;
use gpui::{App, Global};
use serde_json::{Value, json};

use super::seen::frame_at;
use super::{Event, playhead};
use crate::api::{Error, Target, target};
use crate::id::Id;

/// What a cue's name has between the block and the time or frame.
const POSITION_AT: &str = ".position@";

/// How long a block that plays sound alone has to land on a time, past
/// it: a frame's time at 25 frames a second.
const SOUND_LANDING: f64 = 0.04;

/// How much short of so many seconds played a block may be and have
/// played them: a frame's times added up stray by less.
const PLAYED_SLACK: f64 = 1e-6;

/// How much past a whole number of frames a file may end and not have
/// another: as `frame_at` counts them.
const END_SLACK: f64 = 1e-6;

/// Returns `true` if the event type `kind` has the form of the name of a cue,
/// `block.<name>.position@…`.
pub fn is_cue(kind: &str) -> bool {
    kind.strip_prefix("block.")
        .is_some_and(|rest| rest.contains(POSITION_AT))
}

/// The place of a cue.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    /// A time in seconds.
    Time(f64),
    /// The number of a frame, from 0.
    Frame(u64),
    /// A number of seconds to play from the position at which the cue was set.
    MoreTime(f64),
    /// A number of frames to play from the position at which the cue was set.
    MoreFrames(u64),
    /// The last frame. For sound without video, it is a point 0.04 seconds
    /// before the end.
    End,
    /// A number of seconds before the end.
    TimeBeforeEnd(f64),
    /// A number of frames before the end. The last frame is 1.
    FramesBeforeEnd(u64),
}

/// Where a block is, against a cue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Against {
    Before,
    /// At it: in the frame it is, or within a frame past the time it is.
    On,
    Past,
}

impl At {
    /// Where a block at `time` is against it, in a file of `frame_rate`:
    /// frames counted as `playhead` counts them. None for a frame, in one
    /// without frames, and for so much more played, which is no place, or
    /// a place from the end, till it's `placed`.
    fn against(self, time: f64, frame_rate: Option<f64>) -> Option<Against> {
        let fps = frame_rate.filter(|&fps| fps > 0.0);
        let frame = fps.map_or(SOUND_LANDING, |fps| 1.0 / fps);
        let against = match self {
            Self::Frame(at) => match frame_at(time, fps?).cmp(&at) {
                Ordering::Less => Against::Before,
                Ordering::Equal => Against::On,
                Ordering::Greater => Against::Past,
            },
            Self::Time(at) if time < at => Against::Before,
            Self::Time(at) if time < at + frame => Against::On,
            Self::Time(_) => Against::Past,
            Self::MoreTime(_)
            | Self::MoreFrames(_)
            | Self::End
            | Self::TimeBeforeEnd(_)
            | Self::FramesBeforeEnd(_) => return None,
        };
        Some(against)
    }

    /// Where it is in the file the block has `now`: a place from its end
    /// as the time or the frame it is, none in one with no end, a live
    /// stream, or for frames, in one without them.
    fn placed(self, now: &Moment) -> Option<Self> {
        let fps = now.frame_rate.filter(|&fps| fps > 0.0);
        let end = || now.duration.filter(|&end| end.is_finite() && end > 0.0);
        let frames = |end: f64, fps: f64| (end * fps - END_SLACK).ceil().max(0.0) as u64;
        Some(match self {
            Self::End => match fps {
                Some(fps) => Self::Frame(frames(end()?, fps).saturating_sub(1)),
                None => Self::Time((end()? - SOUND_LANDING).max(0.0)),
            },
            Self::TimeBeforeEnd(span) => Self::Time((end()? - span).max(0.0)),
            Self::FramesBeforeEnd(count) => Self::Frame(frames(end()?, fps?).saturating_sub(count)),
            at => at,
        })
    }

    /// Whether it's a frame, or frames, which sound alone hasn't.
    fn in_frames(self) -> bool {
        matches!(
            self,
            Self::Frame(_) | Self::MoreFrames(_) | Self::FramesBeforeEnd(_)
        )
    }

    /// Whether it's counted from the end, which a live stream hasn't.
    fn back_from_end(self) -> bool {
        matches!(
            self,
            Self::End | Self::TimeBeforeEnd(_) | Self::FramesBeforeEnd(_)
        )
    }
}

/// What a cue's name says of a span of 0, before the end or more played.
const SPAN_ABOVE_0: &str = "count more than 0 from where it is, or back from its end";

/// What a cue's time or frame counts from: `@`, `@+` or `@-`.
#[derive(Clone, Copy)]
enum From {
    Start,
    Here,
    End,
}

/// Reads the name of a cue, and returns the name of the block and the place.
///
/// If `name` is not the name of a cue, the error says why.
pub fn parse(name: &str) -> Result<(&str, At), String> {
    let wrong = |why: &str| format!("{name}: {why}");
    let shape = "a cue is block.<block>.position@<time>s or …@<frame>f, …@end, \
                 …@-<before its end>s or f, or …@+<more>s or f";
    let rest = name.strip_prefix("block.").ok_or_else(|| wrong(shape))?;
    let (block, at) = rest.rsplit_once(POSITION_AT).ok_or_else(|| wrong(shape))?;
    if block.is_empty() {
        return Err(wrong("name the block, by its id or label"));
    }
    if at == "end" {
        return Ok((block, At::End));
    }
    let (from, at) = if let Some(span) = at.strip_prefix('+') {
        (From::Here, span)
    } else if let Some(span) = at.strip_prefix('-') {
        (From::End, span)
    } else {
        (From::Start, at)
    };
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let at = if let Some(time) = at.strip_suffix('s') {
        let (whole, part) = time.split_once('.').unwrap_or((time, "0"));
        if !digits(whole) || !digits(part) {
            return Err(wrong("a time is seconds, such as 120 or 120.5, then s"));
        }
        let time: f64 = time.parse().map_err(|_| wrong("a time too far"))?;
        match from {
            From::Start => At::Time(time),
            _ if time <= 0.0 => return Err(wrong(SPAN_ABOVE_0)),
            From::Here => At::MoreTime(time),
            From::End => At::TimeBeforeEnd(time),
        }
    } else if let Some(frame) = at.strip_suffix('f') {
        if !digits(frame) {
            return Err(wrong("a frame is its number, from 0, then f"));
        }
        let frame = frame.parse().map_err(|_| wrong("a frame too far"))?;
        match (from, frame) {
            (From::Start, frame) => At::Frame(frame),
            (_, 0) => return Err(wrong(SPAN_ABOVE_0)),
            (From::Here, frames) => At::MoreFrames(frames),
            (From::End, frames) => At::FramesBeforeEnd(frames),
        }
    } else {
        return Err(wrong("end it with s, for seconds, or f, for frames"));
    };
    Ok((block, at))
}

/// The playback state of a block at one tick, as a cue needs it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    /// The position in seconds.
    pub time: f64,
    /// Counters of everything that moves the position, except playback itself.
    ///
    /// The first counts the files that opened. The second counts the seeks,
    /// here or on the device that the block casts to. The third counts the
    /// moves of the player, such as loops and steps. If one of them changes,
    /// the block landed somewhere.
    pub moves: [u64; 3],
    pub duration: Option<f64>,
    /// The number of frames in a second. `None` for sound without video.
    pub frame_rate: Option<f64>,
}

/// The check whether a block has reached a place. It remembers the block from
/// one tick to the next.
#[derive(Clone, Debug, PartialEq)]
pub struct Watch {
    at: At,
    last: Option<Last>,
    /// For so much more played: how much it has, seconds or frames.
    played: f64,
}

/// A block as last seen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Last {
    moves: [u64; 3],
    time: f64,
    /// It was before the cue.
    before: bool,
}

impl Watch {
    /// Creates a check for the place `at`. The first call of
    /// [`update`](Self::update) sets the start.
    pub fn new(at: At) -> Self {
        Self {
            at,
            last: None,
            played: 0.0,
        }
    }

    /// Returns `true` if the block reached the place since the last call.
    ///
    /// The first call always returns `false`. Later calls return `true` in
    /// these cases:
    ///
    /// - The block played on from before the place, up to it or past it.
    /// - The block landed on the place, within the length of one frame.
    /// - For an amount to play, the block has now played that much.
    ///
    /// A frame is never reached in a file without frames, and a place from the
    /// end is never reached in a stream without an end.
    pub fn update(&mut self, now: &Moment) -> bool {
        if let At::MoreTime(_) | At::MoreFrames(_) = self.at {
            return self.played_on(now);
        }
        let placed = self.at.placed(now);
        let Some(against) = placed.and_then(|at| at.against(now.time, now.frame_rate)) else {
            return false;
        };
        let reached = self.last.is_some_and(|last| {
            if last.moves == now.moves {
                last.before && against != Against::Before
            } else {
                // Landing where it was isn't reaching it.
                now.time != last.time && against == Against::On
            }
        });
        self.last = Some(Last {
            moves: now.moves,
            time: now.time,
            before: against == Against::Before,
        });
        reached
    }

    /// Whether the block, `now`, has played so much more since the cue
    /// was set, and hadn't when last seen: counting only what it played
    /// on from where it was last seen, frames as `playhead` counts them,
    /// for frames, and none at all, for frames, in a file without them.
    fn played_on(&mut self, now: &Moment) -> bool {
        let fps = now.frame_rate.filter(|&fps| fps > 0.0);
        let had = self.has_played();
        if let Some(last) = self.last.filter(|last| last.moves == now.moves) {
            self.played += match (self.at, fps) {
                (At::MoreFrames(_), Some(fps)) => {
                    frame_at(now.time, fps).saturating_sub(frame_at(last.time, fps)) as f64
                }
                (At::MoreFrames(_), None) => 0.0,
                _ => (now.time - last.time).max(0.0),
            };
        }
        self.last = Some(Last {
            moves: now.moves,
            time: now.time,
            before: false,
        });
        !had && self.has_played()
    }

    /// Whether the block has played so much more.
    fn has_played(&self) -> bool {
        match self.at {
            At::MoreTime(span) => self.played >= span - PLAYED_SLACK,
            At::MoreFrames(frames) => self.played >= frames as f64,
            _ => false,
        }
    }
}

/// A cue set.
struct Cue {
    /// As it was set, the type it's told with.
    name: Arc<str>,
    block: Id,
    watch: Watch,
    /// The listener that set it.
    to: UnboundedSender<Event>,
}

/// The cues set, in the order they were.
#[derive(Default)]
struct Cues(Vec<Cue>);

impl Global for Cues {}

/// Sets the cue `name` for the listener `to`, from the current position of its
/// block.
///
/// It replaces a cue with the same name that the listener set before. Returns
/// the id of the block and the id of its window, as `{block, window}`.
///
/// Returns an error if the name is not the name of a cue, or if there is no
/// such block. It also refuses a frame in a file without frames, and a place
/// from the end in a live stream.
pub fn cue(name: &str, to: &UnboundedSender<Event>, cx: &mut App) -> Result<Value, Error> {
    let (block, at) = parse(name).map_err(|why| Error::bad_args("cue", why))?;
    let named = Target {
        window: None,
        block: Some(block.to_owned()),
    };
    let (window, view) = target::block(&named, cx)?;
    let view = view.read(cx);
    let (block, now) = (view.id(), view.moment());
    if at.in_frames() && now.is_some_and(|now| now.frame_rate.is_none()) {
        let why = format!("{name}: block {block} plays sound alone, with no frames");
        return Err(Error::bad_args("cue", why));
    }
    if at.back_from_end() && now.is_some_and(|now| now.duration.is_none()) {
        let why = format!("{name}: block {block} plays a live stream, with no end");
        return Err(Error::bad_args("cue", why));
    }
    let window = target::read(window, cx)?.id();
    set(name, (block, at), now, to, cx);
    Ok(json!({"block": block.to_string(), "window": window.to_string()}))
}

/// Set the cue `name`, at `at` on `block`, told to `to` once reached, in
/// place of one by that name it set before: watched from `now`, as the
/// block is, if it's opened.
fn set(
    name: &str,
    (block, at): (Id, At),
    now: Option<Moment>,
    to: &UnboundedSender<Event>,
    cx: &mut App,
) {
    let mut watch = Watch::new(at);
    if let Some(now) = now {
        watch.update(&now);
    }
    let cues = &mut cx.default_global::<Cues>().0;
    cues.retain(|cue| !cue.to.is_closed() && !(cue.to.same_receiver(to) && *cue.name == *name));
    cues.push(Cue {
        name: name.into(),
        block,
        watch,
        to: to.clone(),
    });
}

/// Moves the cues of the listener `from` to the listener `to`. A client that
/// subscribes again keeps its cues in this way.
pub fn hand_over(from: &UnboundedSender<Event>, to: &UnboundedSender<Event>, cx: &mut App) {
    if let Some(cues) = cx.try_global::<Cues>()
        && cues.0.iter().any(|cue| cue.to.same_receiver(from))
    {
        for cue in &mut cx.global_mut::<Cues>().0 {
            if cue.to.same_receiver(from) {
                cue.to = to.clone();
            }
        }
    }
}

/// Returns `true` if a cue is set on `block`.
pub fn watched(block: Id, cx: &App) -> bool {
    cx.try_global::<Cues>()
        .is_some_and(|cues| cues.0.iter().any(|cue| cue.block == block))
}

/// Returns the number of cues that are set on `block`. A cue whose event was
/// sent is not among them.
#[cfg(test)]
pub fn set_on(block: Id, cx: &App) -> usize {
    cx.try_global::<Cues>().map_or(0, |cues| {
        cues.0.iter().filter(|cue| cue.block == block).count()
    })
}

/// Checks the cues of `block` as it ticks. `now` is its current state.
///
/// It removes each cue that the block reached, and sends its event after the
/// current update is done.
pub fn see(block: Id, now: Moment, cx: &mut App) {
    if !cx.has_global::<Cues>() {
        return;
    }
    let mut reached = Vec::new();
    cx.global_mut::<Cues>().0.retain_mut(|cue| {
        if cue.to.is_closed() {
            return false;
        }
        if cue.block != block || !cue.watch.update(&now) {
            return true;
        }
        reached.push((Arc::clone(&cue.name), cue.to.clone()));
        false
    });
    if !reached.is_empty() {
        cx.defer(move |cx| tell(block, now, reached, cx));
    }
}

/// Removes the cues of blocks that are not in `open`, because they closed.
pub fn forget_closed(open: &[Id], cx: &mut App) {
    if cx.has_global::<Cues>() {
        cx.global_mut::<Cues>()
            .0
            .retain(|cue| !cue.to.is_closed() && open.contains(&cue.block));
    }
}

/// Tell each listener in `reached` its cue, `block` being where `now`
/// says, with its window's id and title and its own, as now.
fn tell(block: Id, now: Moment, reached: Vec<(Arc<str>, UnboundedSender<Event>)>, cx: &App) {
    let named = Target {
        window: None,
        block: Some(block.to_string()),
    };
    let Ok((window, view)) = target::block(&named, cx) else {
        return;
    };
    let Ok(player_window) = target::read(window, cx) else {
        return;
    };
    let at = playhead(now.time, now.duration, now.frame_rate);
    let payload = json!({
        "window_id": player_window.id().to_string(),
        "window_title": player_window.title(cx),
        "block_id": block.to_string(),
        "block_title": view.read(cx).header_title().to_string(),
        "position": at["position"],
        "time": at["time"],
        "frame": at["frame"],
        "duration": now.duration,
    });
    for (name, to) in reached {
        to.unbounded_send(Event::cue(name, payload.clone())).ok();
    }
}

#[cfg(test)]
#[path = "tests/cues.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/cues_properties.rs"]
mod properties;
