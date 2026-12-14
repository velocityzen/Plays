//! The time, as the system tells it or as a test steps it. What decides
//! by the time takes a clock, the system's in the app, and a test steps
//! its own, so a busy machine doesn't change what's decided.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::lock;

/// The system's time, or one a test steps. Clones read the same time.
#[derive(Clone, Debug, Default)]
pub struct Clock(Option<Arc<Mutex<Instant>>>);

impl Clock {
    /// The system's.
    pub fn system() -> Self {
        Self(None)
    }

    /// One that reads `at` till it's stepped, and goes on only as far as
    /// it's stepped: for a test.
    pub fn stepped(at: Instant) -> Self {
        Self(Some(Arc::new(Mutex::new(at))))
    }

    /// The time now.
    pub fn now(&self) -> Instant {
        match &self.0 {
            Some(at) => *lock(at),
            None => Instant::now(),
        }
    }

    /// Step it on by `by`, and its clones with it. The system's goes on of
    /// its own, and isn't stepped.
    pub fn step(&self, by: Duration) {
        if let Some(at) = &self.0 {
            *lock(at) += by;
        }
    }
}

#[cfg(test)]
#[path = "tests/clock.rs"]
mod tests;
