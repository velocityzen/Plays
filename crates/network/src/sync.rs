//! Waiting on other threads for as long as they take: for a value they
//! change (`Watched`), and for word to stop (`Stop`). Those waiting are
//! woken as it comes, not on looking again after a while.

use std::ops::{Deref, DerefMut};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::lock;

/// A value threads wait on to change. It's changed locked, and those
/// waiting are woken as each lock is let go of.
#[derive(Debug, Default)]
pub struct Watched<T> {
    value: Mutex<T>,
    changed: Condvar,
}

impl<T> Watched<T> {
    pub fn new(value: T) -> Self {
        Self {
            value: Mutex::new(value),
            changed: Condvar::new(),
        }
    }

    /// The value, locked: those waiting on it are woken once it's let go
    /// of, to look at it again.
    pub fn lock(&self) -> Changing<'_, T> {
        Changing {
            value: lock(&self.value),
            changed: &self.changed,
        }
    }

    /// The value, locked, once `ready` holds of it, however long that
    /// takes.
    pub fn wait_until(&self, mut ready: impl FnMut(&T) -> bool) -> Changing<'_, T> {
        let mut value = lock(&self.value);
        while !ready(&value) {
            value = self
                .changed
                .wait(value)
                .unwrap_or_else(PoisonError::into_inner);
        }
        Changing {
            value,
            changed: &self.changed,
        }
    }
}

/// A `Watched` value, locked. Those waiting on it are woken as it's let
/// go of.
pub struct Changing<'a, T> {
    value: MutexGuard<'a, T>,
    changed: &'a Condvar,
}

impl<T> Deref for Changing<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for Changing<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

impl<T> Drop for Changing<'_, T> {
    fn drop(&mut self) {
        self.changed.notify_all();
    }
}

/// Word for a thread to stop, which wakes it where it waits for it.
#[derive(Debug, Default)]
pub struct Stop {
    stopped: Mutex<bool>,
    told: Condvar,
}

impl Stop {
    /// Tell it to stop, waking it if it waits.
    pub fn stop(&self) {
        *lock(&self.stopped) = true;
        self.told.notify_all();
    }

    /// Whether it's been told to.
    pub fn stopped(&self) -> bool {
        *lock(&self.stopped)
    }

    /// Wait `tick`, or till it's told to stop if that's sooner: whether it
    /// has been.
    pub fn wait(&self, tick: Duration) -> bool {
        let stopped = lock(&self.stopped);
        let (stopped, _) = self
            .told
            .wait_timeout_while(stopped, tick, |stopped| !*stopped)
            .unwrap_or_else(PoisonError::into_inner);
        *stopped
    }
}

#[cfg(test)]
#[path = "tests/sync.rs"]
mod tests;
