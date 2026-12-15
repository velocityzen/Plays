//! What a number was over the last minute, for its graph, and the most it
//! has been since it was first noted, its peak.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How far back a graph looks.
pub const MINUTE: Duration = Duration::from_secs(60);

/// A number's values over the last minute, oldest first, and its peak.
#[derive(Clone, Debug, Default)]
pub struct History {
    values: VecDeque<(Instant, f64)>,
    peak: Option<f64>,
}

impl History {
    /// Note `value`, as it is at `at`, and forget values more than a
    /// minute before it. One that is no number, or noted before the
    /// latest, is passed over.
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

    /// The most it has been since it was first noted.
    pub fn peak(&self) -> Option<f64> {
        self.peak
    }

    /// The most it has been in the minute it keeps.
    pub fn most(&self) -> Option<f64> {
        self.values.iter().map(|&(_, value)| value).reduce(f64::max)
    }

    /// Its values in the minute up to `now`, oldest first, each with how
    /// long before `now` it was noted.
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
