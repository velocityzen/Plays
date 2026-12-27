//! The history of a number: its values in the last minute for a graph, and its
//! peak.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// The length of time that a graph shows.
pub const MINUTE: Duration = Duration::from_secs(60);

/// The values of a number in the last minute, from the oldest, and its peak.
#[derive(Clone, Debug, Default)]
pub struct History {
    values: VecDeque<(Instant, f64)>,
    peak: Option<f64>,
}

impl History {
    /// Adds the value that the number has at `at`, and removes values that are
    /// more than a minute older.
    ///
    /// It ignores a value that is not a number, and one that is older than the
    /// latest value.
    pub fn note(&mut self, at: Instant, value: f64) {
        if value.is_nan() || self.values.back().is_some_and(|&(latest, _)| at < latest) {
            return;
        }
        self.values.push_back((at, value));
        while self
            .values
            .front()
            .is_some_and(|&(noted, _)| at.saturating_duration_since(noted) > MINUTE)
        {
            self.values.pop_front();
        }
        self.peak = Some(self.peak.map_or(value, |peak| peak.max(value)));
    }

    /// Returns the highest value since the start, or `None` if there is no
    /// value yet.
    pub fn peak(&self) -> Option<f64> {
        self.peak
    }

    /// Returns the highest value of the last minute, or `None` if there is no
    /// value.
    pub fn max(&self) -> Option<f64> {
        self.values.iter().map(|&(_, value)| value).reduce(f64::max)
    }

    /// Returns the values in the minute before `now`, from the oldest. Each
    /// comes with its age at `now`.
    pub fn minute(&self, now: Instant) -> impl Iterator<Item = (Duration, f64)> + '_ {
        self.values
            .iter()
            .map(move |&(at, value)| (now.saturating_duration_since(at), value))
            .filter(|&(ago, _)| ago <= MINUTE)
    }
}

#[cfg(test)]
#[path = "tests/history.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/history_properties.rs"]
mod properties;
