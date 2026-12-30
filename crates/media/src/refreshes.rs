//! How long a refresh of the screen lasts, by when a player's frames show.

use std::collections::VecDeque;
use std::ops::RangeInclusive;
use std::time::Instant;

/// How many of the latest refreshes count.
const KEPT: usize = 15;

/// How long a refresh may last, in seconds: one between two that's longer,
/// or shorter, is a gap in its frames being drawn, or two of a screen's.
const LENGTHS: RangeInclusive<f64> = 0.002..=0.05;

/// The screen refreshes a player's frames were drawn for lately: when the
/// last showed, and how long each of those before it lasted.
#[derive(Default)]
pub(crate) struct Refreshes {
    last: Option<Instant>,
    lasted: VecDeque<f64>,
}

impl Refreshes {
    /// Notes that a refresh a frame is drawn for shows at `at`. Hands back
    /// how long refreshes last from now on, in seconds, the middle of the
    /// latest, unless this one is passed over.
    pub(crate) fn note(&mut self, at: Instant) -> Option<f64> {
        let last = self.last;
        self.last = last.max(Some(at));
        let lasted = at.checked_duration_since(last?)?.as_secs_f64();
        if !LENGTHS.contains(&lasted) {
            return None;
        }
        self.lasted.push_back(lasted);
        if self.lasted.len() > KEPT {
            self.lasted.pop_front();
        }
        let mut sorted = [0.0; KEPT];
        let sorted = &mut sorted[..self.lasted.len()];
        for (to, &from) in sorted.iter_mut().zip(&self.lasted) {
            *to = from;
        }
        sorted.sort_by(f64::total_cmp);
        sorted.get(sorted.len() / 2).copied()
    }
}

#[cfg(test)]
#[path = "tests/refreshes.rs"]
mod tests;
