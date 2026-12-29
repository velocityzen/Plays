//! A test's hooks into a player's previewing: what slows it, and what it
//! counts. And the helpers tests look at a preview with, and the switch
//! that keeps a thread's previews out of the frame cache.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use super::{Previewed, Previewing};
use crate::clock::Time;
use crate::decoder::hooks::PreviewHooks;
use crate::testing::Gate;

thread_local! {
    /// Whether previews this thread makes from now on look in the frame
    /// cache first, as the app's do.
    static FROM_CACHE: Cell<bool> = const { Cell::new(true) };
}

/// Whether previews this thread makes from now on look in the frame cache
/// first.
pub fn from_cache() -> bool {
    FROM_CACHE.get()
}

/// Make previews this thread makes from now on look in the frame cache
/// first, or not.
pub fn set_from_cache(on: bool) {
    FROM_CACHE.set(on);
}

/// What a test slows in a player's previewing, and what that counts.
#[derive(Default)]
pub(in crate::decoder) struct PreviewHooked {
    /// How many times it decoded afresh, from a keyframe.
    starts: AtomicUsize,
    /// How many spots it showed from the frame cache.
    cached: AtomicUsize,
    /// What it showed for each spot, as the spot asked for then, counted.
    shown: Mutex<Vec<(u64, Previewed)>>,
    /// How long it takes over each packet it decodes to a spot, for tests
    /// to ask for another while it does.
    slowed: Mutex<Duration>,
    /// Till when it takes the time it's slowed by over a packet, while it
    /// does.
    taking: Mutex<Option<Instant>>,
    /// The latest time it's read a packet of, in seconds.
    furthest: Mutex<f64>,
    /// Whether it panics over the next packet it decodes.
    panics: AtomicBool,
    /// Where its thread is held once it did all it had to, before it says
    /// that it ended.
    ending: Mutex<Option<Arc<Gate>>>,
}

impl PreviewHooks for PreviewHooked {
    fn shown(&self, changes: u64, previewed: &Previewed) {
        self.shown.lock().push((changes, previewed.clone()));
    }

    fn cached(&self) {
        self.cached.fetch_add(1, Ordering::Relaxed);
    }

    fn read(&self, read: Option<f64>) {
        if let Some(read) = read {
            let mut furthest = self.furthest.lock();
            *furthest = furthest.max(read);
        }
    }

    /// Take the time a test slowed it by over a packet, if any, or panic
    /// over it, once, where a test has it.
    fn decoding(&self, time: &Time) {
        assert!(
            !self.panics.swap(false, Ordering::Relaxed),
            "a test has it panic"
        );
        let slowed = *self.slowed.lock();
        if slowed.is_zero() {
            return;
        }
        let until = time.now() + slowed;
        *self.taking.lock() = Some(until);
        crate::testing::changed();
        time.sleep_until(until);
        *self.taking.lock() = None;
    }

    fn starting(&self) {
        self.starts.fetch_add(1, Ordering::Relaxed);
    }

    fn ending(&self) {
        let gate = self.ending.lock().clone();
        if let Some(gate) = gate {
            gate.pass();
        }
    }
}

impl Previewing {
    /// Whether its decoder is open.
    pub fn holds_decoder(&self) -> bool {
        self.control.state.lock().open
    }

    /// Whether its thread runs.
    pub fn is_running(&self) -> bool {
        self.control.state.lock().runs.any()
    }

    /// How many pictures it keeps.
    pub fn kept(&self) -> usize {
        self.control.state.lock().kept.pictures.len()
    }

    /// How many times it decoded afresh, from a keyframe.
    pub fn starts(&self) -> usize {
        self.control.hooks.starts.load(Ordering::Relaxed)
    }

    /// How many spots it showed from the frame cache.
    pub fn cached(&self) -> usize {
        self.control.hooks.cached.load(Ordering::Relaxed)
    }

    /// What it showed for each spot, as the spot asked for then, counted.
    #[cfg(test)]
    pub(super) fn shown(&self) -> Vec<(u64, Previewed)> {
        self.control.hooks.shown.lock().clone()
    }

    /// The latest time it's read a packet of, in seconds.
    #[cfg(test)]
    pub(super) fn furthest(&self) -> f64 {
        *self.control.hooks.furthest.lock()
    }

    /// Take `each` over each packet decoded to a spot from now on.
    #[cfg(test)]
    pub(super) fn slow(&self, each: Duration) {
        *self.control.hooks.slowed.lock() = each;
    }

    /// Panic over the next packet it decodes to a spot.
    #[cfg(test)]
    pub(super) fn panic_once(&self) {
        self.control.hooks.panics.store(true, Ordering::Relaxed);
    }

    /// Hold its thread at `gate` from now on, once it did all it had to
    /// and before it says that it ended.
    #[cfg(test)]
    pub(super) fn hold_its_end(&self, gate: &Arc<Gate>) {
        *self.control.hooks.ending.lock() = Some(Arc::clone(gate));
    }

    /// Whether it takes the time it's slowed by over a packet now, and
    /// goes on only once its time moves on: its time has yet to come.
    #[cfg(test)]
    pub(super) fn taking(&self) -> bool {
        let now = self.control.time.now();
        self.control
            .hooks
            .taking
            .lock()
            .is_some_and(|until| until > now)
    }
}
