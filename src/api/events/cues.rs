//! Cues: a block reaching a time or a frame, told once, to the listener
//! that set it, as that frame becomes the block's: its name, such as
//! `block.3fa9c2d1.position@120.5s` or `block.intro.position@345f`, is
//! the event's type, and its payload is `block.playback.position`'s.
//!
//! A block reaches a cue as it plays from before it to it or past it,
//! frame by frame (`Watch`), or as it lands on it, within one frame: a
//! seek, a step, a scrub, the next loop or another file starting there.
//! One landing past it doesn't. A block past it when it's set reaches it
//! once it's back before it, looping or sought there, and plays on.
//!
//! Or the time or the frame counted back from its file's end: `…@end`, its
//! last frame, `…@-5s` or `…@-120f`, `-1f` the last; reached each time
//! round a loop, as a time or a frame is. Or a block playing so much more
//! from where it is as the cue is set, `…@+10s` or `…@+300f`: what it
//! plays on counts, what it jumps over, by a seek, a step or a loop,
//! doesn't. Each block watches its own as it ticks (`see`); a cue is gone
//! once told, once its listener stops, or once its block closes.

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

/// Whether an event's type `kind` is a cue's: `block.<name>.position@…`.
pub fn is_cue(kind: &str) -> bool {
    kind.strip_prefix("block.")
        .is_some_and(|rest| rest.contains(POSITION_AT))
}

/// Where a cue is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum At {
    /// A time, in seconds.
    Time(f64),
    /// A frame, from 0, as `playhead` counts them.
    Frame(u64),
    /// So many seconds more played, from where the block is as it's set.
    MoreTime(f64),
    /// So many frames more played.
    MoreFrames(u64),
    /// Its last frame; in sound alone, as long as a frame lands within
    /// before its end.
    End,
    /// So many seconds before its end.
    TimeBeforeEnd(f64),
    /// So many frames before its end: 1, its last.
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

/// The block a cue named `name` is for, by name, and where it is; or why
/// that's no cue's name.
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

/// A block as a cue watches it, as it ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    /// Where it is, in seconds.
    pub time: f64,
    /// Counts what moves it other than playing on: files opened in it,
    /// seeks here or on the device it casts to, and its player's, loops
    /// and steps among them. One changing is a landing.
    pub moves: [u64; 3],
    pub duration: Option<f64>,
    /// None for sound alone.
    pub frame_rate: Option<f64>,
}

/// Whether a block has reached a cue, from what it was like when last
/// seen.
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
    pub fn new(at: At) -> Self {
        Self {
            at,
            last: None,
            played: 0.0,
        }
    }

    /// Whether the block, `now`, has reached the cue since it was last
    /// seen: by playing on from before it to it or past it, or by landing
    /// on it, within a frame; or, for so much more played, by playing on
    /// till it has. Seen first, it hasn't; a frame isn't, in a file
    /// without frames, nor a place from the end, in one without an end.
    pub fn reached(&mut self, now: &Moment) -> bool {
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

/// Tell `to` once the block the cue `name` names reaches it, in place of a
/// cue by that name it set before: from where the block is now. Hands back
/// the block's id and its window's; refuses a name that's no cue's, a
/// block not open, a frame in a file opened without frames, and a place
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
        watch.reached(&now);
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

/// The cues `from` set are `to`'s from now on: a client subscribing
/// again keeps its cues.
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

/// Whether any cue is set on `block`.
pub fn watched(block: Id, cx: &App) -> bool {
    cx.try_global::<Cues>()
        .is_some_and(|cues| cues.0.iter().any(|cue| cue.block == block))
}

/// How many cues are set on `block`: one told is gone.
#[cfg(test)]
pub fn set_on(block: Id, cx: &App) -> usize {
    cx.try_global::<Cues>().map_or(0, |cues| {
        cues.0.iter().filter(|cue| cue.block == block).count()
    })
}

/// `block` ticked, and is as `now` says: the cues on it it has reached
/// are told, once what's ticking has finished, and gone.
pub fn see(block: Id, now: Moment, cx: &mut App) {
    if !cx.has_global::<Cues>() {
        return;
    }
    let mut reached = Vec::new();
    cx.global_mut::<Cues>().0.retain_mut(|cue| {
        if cue.to.is_closed() {
            return false;
        }
        if cue.block != block || !cue.watch.reached(&now) {
            return true;
        }
        reached.push((Arc::clone(&cue.name), cue.to.clone()));
        false
    });
    if !reached.is_empty() {
        cx.defer(move |cx| tell(block, now, reached, cx));
    }
}

/// Forget the cues on blocks not among `open`, closed.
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
