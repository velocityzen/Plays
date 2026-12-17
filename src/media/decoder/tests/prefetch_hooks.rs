//! A test's hooks into a player's prefetching: where it's held, and what
//! it counts. And the helpers tests look at a prefetch with.

use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};

use parking_lot::Mutex;

use super::{Around, Prefetch};
use crate::media::decoder::hooks::PrefetchHooks;
use crate::testing::Gate;

thread_local! {
    /// How many times this thread told a prefetch what it wants.
    static WANTS: Cell<usize> = const { Cell::new(0) };
}

/// Where a test holds a player's prefetching, and what that counts.
#[derive(Default)]
pub(in crate::media::decoder) struct PrefetchHooked {
    /// How many threads its decoder decodes on, once one's opened.
    threads: AtomicI32,
    /// The playhead it last carried a task out around.
    decoded_around: Mutex<Option<Around>>,
    /// Where a test holds it as it decodes, before each packet.
    held: Mutex<Option<Arc<Gate>>>,
    /// The change of what's wanted it waits past, with nothing to do:
    /// set and read with what's wanted locked.
    idle: Mutex<Option<u64>>,
}

impl PrefetchHooks for PrefetchHooked {
    fn wanting(&self) {
        WANTS.with(|wants| wants.set(wants.get() + 1));
    }

    fn idle(&self, seen: Option<u64>) {
        *self.idle.lock() = seen;
        if seen.is_some() {
            crate::testing::changed();
        }
    }

    fn decoding_on(&self, threads: i32) {
        self.threads.store(threads, Ordering::Relaxed);
    }

    /// Wait at the gate a test holds it at, if it does.
    fn decoding(&self) {
        let held = self.held.lock().clone();
        if let Some(gate) = held {
            gate.pass();
        }
    }

    fn carried_out(&self, around: Around) {
        *self.decoded_around.lock() = Some(around);
    }
}

impl Prefetch {
    /// How many times this thread told a prefetch what it wants.
    pub fn wants_here() -> usize {
        WANTS.with(Cell::get)
    }

    /// What it fills the cache around now.
    pub fn wanted(&self) -> Option<Around> {
        self.control.wanted().0
    }

    /// The playhead it last carried a task out around, to the end; none
    /// before any: unlike `is_busy`, it stays once it's done.
    pub fn decoded_around(&self) -> Option<Around> {
        *self.control.hooks.decoded_around.lock()
    }

    /// How many threads its decoder decoded on, the last it opened; 0
    /// before any.
    pub fn threads(&self) -> i32 {
        self.control.hooks.threads.load(Ordering::Relaxed)
    }

    /// Whether it has done all there is to do for what's wanted now, and
    /// waits for that to change.
    pub fn is_idle(&self) -> bool {
        let wanted = self.control.wanted.lock();
        *self.control.hooks.idle.lock() == Some(wanted.changes)
    }

    /// Hold it as it decodes, before each packet, at the gate given, till
    /// the test opens it.
    pub fn hold(&self) -> Arc<Gate> {
        let gate = Arc::new(Gate::default());
        *self.control.hooks.held.lock() = Some(gate.clone());
        gate
    }
}
