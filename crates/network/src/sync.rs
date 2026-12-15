//! Waiting on other threads for as long as they take: for word to stop
//! (`Stop`), and, in tests (the `testing` feature), for a value they
//! change (`Watched`). Those waiting are woken as it comes, not on
//! looking again after a while.

#[cfg(any(test, feature = "testing"))]
use std::ops::{Deref, DerefMut};
#[cfg(any(test, feature = "testing"))]
use std::sync::MutexGuard;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Duration;

use crate::lock;

/// A value threads wait on to change, for tests. It's changed locked, and
/// those waiting are woken as each lock is let go of.
#[cfg(any(test, feature = "testing"))]
#[derive(Debug, Default)]
pub struct Watched<T> {
    value: Mutex<T>,
    changed: Condvar,
}

#[cfg(any(test, feature = "testing"))]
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
#[cfg(any(test, feature = "testing"))]
pub struct Changing<'a, T> {
    value: MutexGuard<'a, T>,
    changed: &'a Condvar,
}

#[cfg(any(test, feature = "testing"))]
impl<T> Deref for Changing<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.value
    }
}

#[cfg(any(test, feature = "testing"))]
impl<T> DerefMut for Changing<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.value
    }
}

#[cfg(any(test, feature = "testing"))]
impl<T> Drop for Changing<'_, T> {
    fn drop(&mut self) {
        self.changed.notify_all();
    }
}

/// Word for a thread to stop, which wakes it where it waits for it.
/// Whether it's been told is a flag read with no lock.
#[derive(Debug, Default)]
pub struct Stop {
    stopped: AtomicBool,
    /// Held as it's told, and as a wait looks whether it has been, so a
    /// wait about to begin isn't missed.
    telling: Mutex<()>,
    told: Condvar,
}

impl Stop {
    /// Tell it to stop, waking it if it waits.
    pub fn stop(&self) {
        let telling = lock(&self.telling);
        self.stopped.store(true, Ordering::Relaxed);
        drop(telling);
        self.told.notify_all();
    }

    /// Whether it's been told to.
    #[inline]
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    /// Wait `tick`, or till it's told to stop if that's sooner: whether it
    /// has been.
    pub fn wait(&self, tick: Duration) -> bool {
        let telling = lock(&self.telling);
        let (telling, _) = self
            .told
            .wait_timeout_while(telling, tick, |()| !self.stopped())
            .unwrap_or_else(PoisonError::into_inner);
        drop(telling);
        self.stopped()
    }
}

#[cfg(test)]
#[path = "tests/sync.rs"]
mod tests;
