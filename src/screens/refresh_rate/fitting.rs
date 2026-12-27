//! Chooses the refresh rate for a video.
//!
//! A screen shows a video evenly if it refreshes a whole number of times for
//! each frame. A 60 Hz screen shows the frames of a film at 24 frames per
//! second for 2 and 3 refreshes in turn, which is visible when the camera
//! moves.
//!
//! The frame rates of films and TV come in pairs that differ by 0.1%, such as
//! 23.976 and 24. A screen at the other rate of the pair still fits, but it
//! shows one frame longer from time to time.

use serde::{Deserialize, Serialize};

/// One of the ways in which a screen can refresh.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
pub struct Mode {
    /// The number that the system gives the mode. It does not change while the
    /// screen is connected.
    pub id: u64,
    /// The number of refreshes per second.
    pub rate: f64,
}

/// The modes of a screen that show the same size, scale and colors.
#[derive(Clone, PartialEq, Debug)]
pub struct Modes {
    pub now: Mode,
    /// All of them, with the one in use now.
    pub all: Vec<Mode>,
}

/// How well a refresh rate fits a frame rate.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fit {
    /// The video looks even: each frame shows for the same number of
    /// refreshes, or is off by so little that nobody sees it.
    Even,
    /// A frame shows one refresh longer or shorter now and then, as for 23.976
    /// frames per second at 24 Hz.
    Nearly,
}

/// The largest part by which an even rate can be off. This is half the
/// distance between 23.976 and 24, because systems round their rates.
const EVEN: f64 = 0.0005;
/// The largest part by which a rate can be off that nearly fits. The two rates
/// of a pair differ by 0.001, and systems round their rates.
const NEARLY: f64 = 0.0015;
/// The lowest rate at which nobody sees one refresh too many. It takes a
/// hundredth of a second there.
const FAST: f64 = 100.0;

/// Returns how well `rate` fits `frame_rate`, both per second, or `None` if it
/// does not fit.
pub fn fit(rate: f64, frame_rate: f64) -> Option<Fit> {
    let off = off(rate, frame_rate)?;
    if off <= EVEN || (off <= NEARLY && rate >= FAST) {
        Some(Fit::Even)
    } else if off <= NEARLY {
        Some(Fit::Nearly)
    } else {
        None
    }
}

/// The part by which `rate` is off the nearest multiple of `frame_rate`: none
/// with fewer refreshes than frames, or without rates.
fn off(rate: f64, frame_rate: f64) -> Option<f64> {
    let refreshes = (rate / frame_rate).round();
    (refreshes.is_finite() && refreshes >= 1.0)
        .then(|| (rate / (frame_rate * refreshes) - 1.0).abs())
}

/// Returns the mode for a video with `frame_rate` frames per second.
///
/// `own` is the mode that the screen had before Plays changed it. A screen
/// that shows the video evenly stays as it is, because each change turns it
/// black for a moment. Otherwise, this is the mode that fits best. If several
/// fit equally, it is the one with the rate nearest to `own`, and of a pair
/// such as 119.88 and 120 the exact one. If none fits, it is `own`.
pub fn choose(modes: &Modes, own: Mode, frame_rate: f64) -> Mode {
    let best = |wanted: Fit| {
        let fitting = || {
            (modes.all.iter().copied())
                .filter(move |mode| fit(mode.rate, frame_rate) == Some(wanted))
        };
        let far = |mode: &Mode| distance(mode.rate, own.rate);
        // Of two as near, as 30 and 120 are to 60, the faster one.
        let nearest =
            fitting().min_by(|a, b| (far(a).total_cmp(&far(b))).then(b.rate.total_cmp(&a.rate)))?;
        fitting()
            .filter(|mode| distance(mode.rate, nearest.rate) <= NEARLY)
            .min_by(|a, b| {
                let off = |mode: &Mode| off(mode.rate, frame_rate).unwrap_or(f64::MAX);
                off(a).total_cmp(&off(b))
            })
    };
    match fit(modes.now.rate, frame_rate) {
        Some(Fit::Even) => modes.now,
        Some(Fit::Nearly) => best(Fit::Even).unwrap_or(modes.now),
        None => best(Fit::Even).or_else(|| best(Fit::Nearly)).unwrap_or(own),
    }
}

/// How far apart two rates are, as a factor: 30 and 120 are as far from 60.
fn distance(a: f64, b: f64) -> f64 {
    (a / b).ln().abs()
}

#[cfg(test)]
#[path = "tests/fitting.rs"]
pub(super) mod tests;

#[cfg(test)]
#[path = "tests/fitting_properties.rs"]
mod properties;
