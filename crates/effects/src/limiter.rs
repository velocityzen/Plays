//! How far to turn the sound down, so that no sample goes past full scale.
//!
//! The limiter hears of each frame a little before it's played. It takes the
//! lowest gain that the frames in that time need, lets it rise again slowly,
//! and evens it out over the same time. So the gain is down when a loud frame
//! plays, and it goes there without a step.

use std::collections::VecDeque;

/// How long before it plays the limiter hears of a frame, in seconds.
const LOOK_AHEAD: f64 = 0.005;
/// How long the gain takes to rise most of the way back, in seconds.
const RELEASE: f64 = 0.1;
/// As near to the gain it rises to, it's there.
const THERE: f64 = 1e-4;

pub(crate) struct Limiter {
    /// The gains the last frames need, each with the number of its frame,
    /// but for those that a later one needs less than: rising, so the first
    /// is the lowest.
    lowest: VecDeque<(u64, f32)>,
    /// The number of frames heard of.
    count: u64,
    /// The gain as it last was, down at once and up slowly: in steps too
    /// small for an `f32`.
    gain: f64,
    release: f64,
    /// The last of those gains, a frame each, which the gain that's applied
    /// is the average of.
    last: Vec<f64>,
    /// Their sum, and how many are below 1.
    sum: f64,
    lowered: usize,
}

impl Limiter {
    pub(crate) fn new(rate: u32) -> Self {
        let window = (f64::from(rate) * LOOK_AHEAD) as usize + 1;
        Self {
            lowest: VecDeque::with_capacity(window + 1),
            count: 0,
            gain: 1.0,
            release: 1.0 - (-1.0 / (f64::from(rate) * RELEASE)).exp(),
            last: vec![1.0; window],
            sum: window as f64,
            lowered: 0,
        }
    }

    /// How many frames after a frame its gain is known.
    pub(crate) fn look_ahead(&self) -> usize {
        self.last.len() - 1
    }

    /// Start again, as new.
    pub(crate) fn reset(&mut self) {
        self.lowest.clear();
        self.gain = 1.0;
        self.last.fill(1.0);
        self.sum = self.last.len() as f64;
        self.lowered = 0;
    }

    /// Whether it turns nothing down, nor is about to.
    pub(crate) fn is_open(&self) -> bool {
        self.lowered == 0
    }

    /// The next frame needs a gain of `needs`, up to 1, or less: the gain of
    /// the frame `look_ahead` before it.
    pub(crate) fn next(&mut self, needs: f32) -> f32 {
        let window = self.last.len();
        while (self.lowest.back()).is_some_and(|&(_, gain)| gain >= needs) {
            self.lowest.pop_back();
        }
        self.lowest.push_back((self.count, needs));
        if (self.lowest.front()).is_some_and(|&(at, _)| at + window as u64 <= self.count) {
            self.lowest.pop_front();
        }
        let lowest = self
            .lowest
            .front()
            .map_or(1.0, |&(_, gain)| f64::from(gain));
        self.gain = if lowest - self.gain < THERE {
            lowest
        } else {
            self.gain + (lowest - self.gain) * self.release
        };

        let at = (self.count % window as u64) as usize;
        let before = std::mem::replace(&mut self.last[at], self.gain);
        self.lowered += usize::from(self.gain < 1.0);
        self.lowered -= usize::from(before < 1.0);
        self.count += 1;
        if self.lowered == 0 {
            // Exactly 1, and what rounding left in the sum is let go of.
            self.sum = window as f64;
            return 1.0;
        }
        self.sum += self.gain - before;
        (self.sum / window as f64) as f32
    }
}

#[cfg(test)]
#[path = "tests/limiter.rs"]
mod tests;
