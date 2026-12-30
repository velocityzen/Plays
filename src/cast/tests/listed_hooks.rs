//! A test's helpers for the devices found: fakes, as if a search found them.

use network::{Found, Identified};

use super::Listed;

impl<D: Identified> Listed<D> {
    /// These fakes.
    pub fn of(fakes: Vec<D>) -> Self {
        let listed = Self::default();
        listed.set(fakes);
        listed
    }

    /// These are found now instead.
    pub fn set(&self, fakes: Vec<D>) {
        let mut devices = self.0.lock();
        *devices = Default::default();
        for fake in fakes {
            devices.take(Found::Added(fake));
        }
    }
}
