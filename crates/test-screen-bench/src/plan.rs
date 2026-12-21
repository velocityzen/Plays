//! What each run does to the player, the same every run so their numbers
//! compare: where clicks land, how drags sweep, how long keys are held,
//! how long it plays at each speed, and when what it uses is read.

use clap::ValueEnum;
use serde::{Deserialize, Serialize};

use crate::reference::Clip;

/// What a run does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Scenario {
    /// Clicks on the seek bar, each far from the one before.
    Click,
    /// Drags along the seek bar, and releases.
    Drag,
    /// The key that seeks forward, held.
    HoldSeek,
    /// The key that steps a frame forward, held, from partway in
    /// (`STEPS_FROM`).
    HoldStep,
    /// The key that steps a frame back, held, from partway in
    /// (`STEPS_FROM`).
    HoldBack,
    /// Played from near the start at each speed, what's shown and what it
    /// uses measured.
    Play,
    /// Played at normal speed as `Play` is, the pointer moving along the
    /// seek bar meanwhile, not pressed.
    Hover,
    /// What it holds in memory opened, played, dragged and paused, and
    /// what it uses paused.
    Memory,
}

impl Scenario {
    pub const ALL: [Self; 8] = [
        Self::Click,
        Self::Drag,
        Self::HoldSeek,
        Self::HoldStep,
        Self::HoldBack,
        Self::Play,
        Self::Hover,
        Self::Memory,
    ];

    /// Its name, as it's asked for.
    pub fn name(self) -> &'static str {
        match self {
            Self::Click => "click",
            Self::Drag => "drag",
            Self::HoldSeek => "hold-seek",
            Self::HoldStep => "hold-step",
            Self::HoldBack => "hold-back",
            Self::Play => "play",
            Self::Hover => "hover",
            Self::Memory => "memory",
        }
    }

    /// Where on the seek bar it's clicked first, as a part of its length,
    /// a key held from there: the keys that step a frame
    /// (`STEPS_FROM`); none for the rest.
    pub fn held_from(self) -> Option<f64> {
        match self {
            Self::HoldStep | Self::HoldBack => Some(STEPS_FROM),
            Self::Click | Self::Drag | Self::HoldSeek | Self::Play | Self::Hover | Self::Memory => {
                None
            }
        }
    }
}

/// Where the clicks land, as parts of the seek bar's length: spread over
/// it, each far from the one before, so none lands in what the last
/// decoded.
pub const CLICKS: [f64; 12] = [
    0.58, 0.13, 0.86, 0.37, 0.07, 0.71, 0.24, 0.93, 0.49, 0.27, 0.79, 0.19,
];
/// Seconds from one click to the next.
pub const CLICK_EVERY: f64 = 1.6;

/// The first drag: from, to and how long it takes, in seconds; it rests,
/// pressed, then goes back.
pub const SWEEP: (f64, f64, f64) = (0.05, 0.95, 3.0);
pub const SWEEP_REST: f64 = 0.5;
pub const SWEEP_BACK: (f64, f64) = (0.30, 1.5);
/// Shorter drags after it, each from where the last let go to these, in
/// this long: a release's time depends on how far past a keyframe it
/// lands, so one alone is mostly luck.
pub const DRAGS: [f64; 3] = [0.44, 0.67, 0.16];
pub const DRAG_SECONDS: f64 = 1.0;
/// Seconds left after a release for the picture to settle.
pub const AFTER_RELEASE: f64 = 2.0;
/// Seconds between mouse moves: a mouse's 125 a second.
pub const MOVE_EVERY: f64 = 0.008;

/// Seconds a key is held, before it repeats, and between repeats: the
/// quickest macOS's keyboard settings repeat.
pub const HOLD_SECONDS: f64 = 4.0;
pub const REPEAT_DELAY: f64 = 0.225;
pub const REPEAT_EVERY: f64 = 0.030;
/// Seconds left after a key is let go of for the picture to settle.
pub const AFTER_HOLD: f64 = 2.5;
/// Where the keys that step a frame are held from, as a part of the seek
/// bar's length, clicked there first. A run pauses where it first sees the
/// clip move: too near the start to step back through as long as it's
/// held, and at another frame as the window shows the clip sooner or
/// later, from which a step on may go through frames that can't be told
/// apart, flat or still, and read as the picture standing still.
pub const STEPS_FROM: f64 = 0.5;

/// A speed played at, and how many presses of the key that plays faster
/// take the player there from normal speed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speed {
    pub speed: f64,
    pub presses: usize,
}

/// A speed as it's played on a clip: for how many seconds it's measured,
/// and from where, as a part of the seek bar's length.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    pub speed: Speed,
    pub seconds: f64,
    pub from: f64,
}

/// The earliest each speed is played from, as a part of the seek bar's
/// length.
pub const PLAY_FROM: f64 = 0.02;
/// Seconds it plays before it's measured, to be under way.
pub const PLAY_SETTLE: f64 = 0.8;
/// The most seconds each speed is measured for, and the fewest: a clip too
/// short to play that long at a speed isn't played at it.
pub const PLAY_SECONDS: f64 = 10.0;
pub const PLAY_SHORTEST: f64 = 3.0;
/// Seconds of the clip's end left unplayed.
const PLAY_MARGIN: f64 = 1.0;

/// The speed played at while the pointer moves along the seek bar: normal.
pub const HOVERED: Speed = Speed {
    speed: 1.0,
    presses: 0,
};
/// Where along the seek bar the pointer moves while it's played, back and
/// forth, and how long it takes each way, in seconds.
pub const HOVER_SWEEP: (f64, f64, f64) = (0.05, 0.95, 2.0);

/// Seconds after opening the clip, pressing play and letting go of a drag
/// at which what's held in memory is read: while it's busy, and once it has
/// settled.
pub const MEMORY_AFTER: [f64; 2] = [1.5, 6.0];
/// Seconds paused while what it uses paused is measured.
pub const PAUSED_SECONDS: f64 = 10.0;
/// The drag after which memory is read: from, to, and how long it takes.
pub const MEMORY_DRAG: (f64, f64, f64) = (0.2, 0.6, 1.0);

/// Each of `speeds` as it's played on `clip`: from the start of its busiest
/// stretch, where most frames can be told from the one before, as long as
/// it's measured, settling first; those it's too short for left out.
pub fn stretches(speeds: &[Speed], clip: &Clip) -> Vec<Stretch> {
    let duration = clip.duration();
    speeds
        .iter()
        .filter_map(|&speed| {
            let seconds = play_seconds(duration, speed.speed)?;
            let span = speed.speed * (PLAY_SETTLE + seconds);
            let to = 1.0 - PLAY_MARGIN / duration;
            let from = clip.busiest(span, PLAY_FROM, to);
            Some(Stretch {
                speed,
                seconds,
                from,
            })
        })
        .collect()
}

/// How long `speed` is measured on a clip `duration` seconds long: as long
/// as it plays from `PLAY_FROM` without nearing the end, up to
/// `PLAY_SECONDS`; none where that's under `PLAY_SHORTEST`.
pub fn play_seconds(duration: f64, speed: f64) -> Option<f64> {
    if speed <= 0.0 {
        return None;
    }
    let left = duration * (1.0 - PLAY_FROM) - PLAY_MARGIN;
    let seconds = (left / speed - PLAY_SETTLE).min(PLAY_SECONDS);
    (seconds >= PLAY_SHORTEST).then_some(seconds)
}

/// The speed `value` gives, as SPEED=PRESSES.
pub fn speed(value: &str) -> Result<Speed, String> {
    let (speed, presses) = value
        .split_once('=')
        .ok_or_else(|| format!("{value} isn't SPEED=PRESSES"))?;
    let speed: f64 = speed
        .trim()
        .parse()
        .map_err(|err| format!("{speed}: {err}"))?;
    if !(speed.is_finite() && speed > 0.0) {
        return Err(format!("{speed} isn't a speed"));
    }
    let presses = presses
        .trim()
        .parse()
        .map_err(|err| format!("{presses}: {err}"))?;
    Ok(Speed { speed, presses })
}

/// How many times a held key presses: once, then each repeat.
pub fn held_presses() -> usize {
    1 + ((HOLD_SECONDS - REPEAT_DELAY) / REPEAT_EVERY).ceil() as usize
}

/// How far from `from` to `to` a sweep taking `seconds` is after `elapsed`.
pub fn along(from: f64, to: f64, elapsed: f64, seconds: f64) -> f64 {
    from + (to - from) * (elapsed / seconds).clamp(0.0, 1.0)
}

/// Where sweeps from `from` to `to` and back, each taking `seconds`, are
/// after `elapsed`.
pub fn back_and_forth(from: f64, to: f64, elapsed: f64, seconds: f64) -> f64 {
    let sweeps = (elapsed / seconds).max(0.0);
    let into = sweeps.fract() * seconds;
    if (sweeps as u64).is_multiple_of(2) {
        along(from, to, into, seconds)
    } else {
        along(to, from, into, seconds)
    }
}

#[cfg(test)]
#[path = "tests/plan.rs"]
mod tests;
