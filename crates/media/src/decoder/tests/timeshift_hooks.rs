//! A test's hooks into a recording to play behind live: fewer keyframes
//! kept, and what a test reads of it.

use super::{Hooks, Recorder};

/// The most keyframes a test's recording keeps, so a test fills it.
pub const MOST_KEYS: usize = 16;

/// A test's hooks.
pub struct Hooked;

impl Hooks for Hooked {
    /// `MOST_KEYS`, a test's.
    fn most_keys() -> usize {
        MOST_KEYS
    }
}

impl Recorder {
    /// How many times a read has waited for more.
    #[cfg(test)]
    pub(in crate::decoder) fn waits(&self) -> u64 {
        self.shift.kept.lock().waits.get()
    }
}
