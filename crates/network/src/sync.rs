//! Waits for other threads without a timer.
//!
//! [`Stop`] tells a thread to stop, and [`Watched`] is a value that other
//! threads change. A waiting thread wakes when the change happens.

use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use crate::lock;

/// A shared value that threads can wait on.
///
/// You change the value under a lock. Each time that a lock is released, the
/// waiting threads look at the value again.
#[derive(Debug, Default)]
pub struct Watched<T> {
    value: Mutex<T>,
    changed: Condvar,
}

impl<T> Watched<T> {
    /// Wraps `value`.
    pub fn new(value: T) -> Self {
        Self {
            value: Mutex::new(value),
            changed: Condvar::new(),
        }
    }

    /// Locks and returns the value. The waiting threads wake when the lock is
    /// released.
    pub fn lock(&self) -> Changing<'_, T> {
        Changing {
            value: lock(&self.value),
            changed: &self.changed,
        }
    }

    /// Waits until `ready` returns `true` for the value, then returns it
    /// locked. There is no time limit.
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

/// A locked [`Watched`] value. The waiting threads wake when it is dropped.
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

/// A signal that tells a thread to stop. It wakes the thread if the thread
/// waits for it.
#[derive(Debug, Default)]
pub struct Stop {
    stopped: AtomicBool,
    /// Held as it's told, and as a wait looks whether it has been, so a
    /// wait about to begin isn't missed.
    telling: Mutex<()>,
    told: Condvar,
}

impl Stop {
    /// Sets the signal, and wakes the thread that waits for it.
    pub fn stop(&self) {
        let telling = lock(&self.telling);
        self.stopped.store(true, Ordering::Relaxed);
        drop(telling);
        self.told.notify_all();
    }

    /// Returns `true` if the signal is set. This function does not lock.
    #[inline]
    pub fn stopped(&self) -> bool {
        self.stopped.load(Ordering::Relaxed)
    }

    /// Waits for the time `tick`, or until the signal is set. Returns `true`
    /// if the signal is set.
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
