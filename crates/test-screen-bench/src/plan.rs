//! The steps of each scenario.
//!
//! The steps are the same in every run, so that the results can be compared.
//! Positions on the seek bar are shares of its length, from 0 at the left end
//! to 1 at the right end.

use clap::ValueEnum;
use serde::{Deserialize, Serialize};

use crate::reference::Clip;

/// The kind of a run.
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
    /// All scenarios.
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

    /// Returns the name of the scenario on the command line and in file names.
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

    /// Returns the position to click before a key is held, or `None` if the
    /// scenario needs no such click.
    ///
    /// Only the scenarios that step through single frames need one. The
    /// position is [`STEPS_FROM`].
    pub fn held_from(self) -> Option<f64> {
        match self {
            Self::HoldStep | Self::HoldBack => Some(STEPS_FROM),
            Self::Click | Self::Drag | Self::HoldSeek | Self::Play | Self::Hover | Self::Memory => {
                None
            }
        }
    }
}

/// The positions of the clicks.
///
/// Each position is far from the previous one. A click therefore never lands
/// in the part that the player decoded for the last click.
pub const CLICKS: [f64; 12] = [
    0.58, 0.13, 0.86, 0.37, 0.07, 0.71, 0.24, 0.93, 0.49, 0.27, 0.79, 0.19,
];
/// The time from one click to the next, in seconds.
pub const CLICK_EVERY: f64 = 1.6;

/// The first drag: its start position, its end position and its duration in
/// seconds.
///
/// The mouse then rests for [`SWEEP_REST`] with the button pressed, and goes
/// back as in [`SWEEP_BACK`].
pub const SWEEP: (f64, f64, f64) = (0.05, 0.95, 3.0);
/// The rest in the first drag, in seconds.
pub const SWEEP_REST: f64 = 0.5;
/// The way back in the first drag: its end position and its duration in
/// seconds.
pub const SWEEP_BACK: (f64, f64) = (0.30, 1.5);
/// The end positions of the shorter drags that follow. Each drag starts where
/// the last one ended.
///
/// There are several drags, because the settle time depends on the distance of
/// the release from a keyframe. A single drag gives a random result.
pub const DRAGS: [f64; 3] = [0.44, 0.67, 0.16];
/// The duration of each shorter drag, in seconds.
pub const DRAG_SECONDS: f64 = 1.0;
/// The time for the picture to settle after a release, in seconds.
pub const AFTER_RELEASE: f64 = 2.0;
/// The time between two moves of the mouse, in seconds. A real mouse also
/// sends 125 moves per second.
pub const MOVE_EVERY: f64 = 0.008;

/// The time that a key is held, in seconds.
pub const HOLD_SECONDS: f64 = 4.0;
/// The time before a held key starts to repeat, in seconds. This is the
/// shortest delay in the keyboard settings of macOS.
pub const REPEAT_DELAY: f64 = 0.225;
/// The time between two repeats of a held key, in seconds. This is the fastest
/// rate in the keyboard settings of macOS.
pub const REPEAT_EVERY: f64 = 0.030;
/// The time for the picture to settle after a held key is released, in
/// seconds.
pub const AFTER_HOLD: f64 = 2.5;
/// The position to click before a key that steps through single frames is
/// held.
///
/// Without this click, the steps start where the run paused the clip. That
/// position is too near the start for the steps back. It is also different in
/// each run, and can be in a part where the frames all look the same.
pub const STEPS_FROM: f64 = 0.5;

/// A playback speed, with the way to set it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speed {
    /// The speed. 1 is normal speed.
    pub speed: f64,
    /// How often to press the key for faster playback to get from normal speed
    /// to this speed.
    pub presses: usize,
}

/// The part of a clip that is played at one speed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stretch {
    /// The playback speed.
    pub speed: Speed,
    /// The length of the measurement in seconds.
    pub seconds: f64,
    /// The position on the seek bar where playback starts.
    pub from: f64,
}

/// The earliest position from which a speed is played.
pub const PLAY_FROM: f64 = 0.02;
/// The playback time before the measurement starts, in seconds.
pub const PLAY_SETTLE: f64 = 0.8;
/// The longest measurement of one speed, in seconds.
pub const PLAY_SECONDS: f64 = 10.0;
/// The shortest measurement of one speed, in seconds. If a clip is too short
/// for this, the speed is not played.
pub const MIN_PLAY_SECONDS: f64 = 3.0;
/// Seconds of the clip's end left unplayed.
const PLAY_MARGIN: f64 = 1.0;

/// The speed for the scenario in which the pointer moves along the seek bar.
/// This is normal speed.
pub const HOVERED: Speed = Speed {
    speed: 1.0,
    presses: 0,
};
/// The movement of the pointer along the seek bar during playback: both end
/// positions, and the duration of one way in seconds.
pub const HOVER_SWEEP: (f64, f64, f64) = (0.05, 0.95, 2.0);

/// The two delays before the memory is read, in seconds.
///
/// They start when the clip opens, when playback starts and when a drag ends.
/// The player is still busy at the first reading, and settled at the second
/// one.
pub const MEMORY_AFTER: [f64; 2] = [1.5, 6.0];
/// The length of the measured pause, in seconds.
pub const PAUSED_SECONDS: f64 = 10.0;
/// The drag before the memory is read: its start position, its end position
/// and its duration in seconds.
pub const MEMORY_DRAG: (f64, f64, f64) = (0.2, 0.6, 1.0);

/// Returns the part of `clip` to play at each of `speeds`.
///
/// Each part is where the most frames differ from the frame before, because
/// skipped frames are only visible there. Speeds for which the clip is too
/// short are left out.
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

/// Returns the length of the measurement for a clip of `duration` seconds at
/// `speed`, in seconds.
///
/// The result is at most [`PLAY_SECONDS`]. Returns `None` if the clip is too
/// short to play for [`MIN_PLAY_SECONDS`], or if the speed is not above 0.
pub fn play_seconds(duration: f64, speed: f64) -> Option<f64> {
    if speed <= 0.0 {
        return None;
    }
    let left = duration * (1.0 - PLAY_FROM) - PLAY_MARGIN;
    let seconds = (left / speed - PLAY_SETTLE).min(PLAY_SECONDS);
    (seconds >= MIN_PLAY_SECONDS).then_some(seconds)
}

/// Reads a speed from a text of the form `SPEED=PRESSES`, such as `2=4`.
///
/// # Errors
///
/// Returns an error if the text does not have this form, or if the speed is
/// not a number above 0.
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

/// Returns the number of key events that a held key sends, which are the first
/// press and all repeats.
pub fn held_presses() -> usize {
    1 + ((HOLD_SECONDS - REPEAT_DELAY) / REPEAT_EVERY).ceil() as usize
}

/// Returns the position of a movement from `from` to `to` after `elapsed`
/// seconds.
///
/// The whole movement takes `seconds`. The result stays between both ends.
pub fn along(from: f64, to: f64, elapsed: f64, seconds: f64) -> f64 {
    from + (to - from) * (elapsed / seconds).clamp(0.0, 1.0)
}

/// Returns the position of an endless movement between `from` and `to` after
/// `elapsed` seconds.
///
/// Each way takes `seconds`. The movement starts at `from`.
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
