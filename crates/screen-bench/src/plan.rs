//! What each run does to the player, the same every run so their numbers
//! compare: where clicks land, how drags sweep, how long keys are held.

use clap::ValueEnum;
use serde::{Deserialize, Serialize};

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
    /// The key that steps a frame forward, held.
    HoldStep,
}

impl Scenario {
    pub const ALL: [Self; 4] = [Self::Click, Self::Drag, Self::HoldSeek, Self::HoldStep];

    /// Its name, as it's asked for.
    pub fn name(self) -> &'static str {
        match self {
            Self::Click => "click",
            Self::Drag => "drag",
            Self::HoldSeek => "hold-seek",
            Self::HoldStep => "hold-step",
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

/// How many times a held key presses: once, then each repeat.
pub fn held_presses() -> usize {
    1 + ((HOLD_SECONDS - REPEAT_DELAY) / REPEAT_EVERY).ceil() as usize
}

/// How far from `from` to `to` a sweep taking `seconds` is after `elapsed`.
pub fn along(from: f64, to: f64, elapsed: f64, seconds: f64) -> f64 {
    from + (to - from) * (elapsed / seconds).clamp(0.0, 1.0)
}

#[cfg(test)]
#[path = "tests/plan.rs"]
mod tests;
