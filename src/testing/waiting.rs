//! Waiting on what threads do, never on the time: a gate a test holds a
//! thread at, where it would be slow, and news a thread rings as it
//! publishes what a test looks at.

use std::thread::{self, ThreadId};

use parking_lot::{Condvar, Mutex};

/// Where a thread waits while a test holds it, in place of something slow:
/// a file far away, a frame that takes long to make. A test can wait till
/// a thread waits at it, then let it through, one at a time or all.
///
/// What should never come to it can be kept from it: a thread that comes
/// panics, and so does a test waiting at it from then on, to fail where
/// it does rather than wait for ever.
#[derive(Default)]
pub struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

#[derive(Default)]
struct GateState {
    /// How many more may pass: all while `None`.
    passes: Option<usize>,
    /// No thread may come to it.
    shut: bool,
    /// The thread that may not come to it.
    kept_from: Option<ThreadId>,
    /// The thread that passes it at once, held or not.
    let_by: Option<ThreadId>,
    /// A thread came that may not have.
    broken: bool,
    /// Threads waiting at it now.
    waiting: usize,
    /// Threads that went through.
    passed: usize,
}

impl Gate {
    /// One held: none passes till it's let.
    pub fn held() -> Self {
        let gate = Self::default();
        gate.hold();
        gate
    }

    /// Let none pass from now on.
    pub fn hold(&self) {
        self.state.lock().passes = Some(0);
    }

    /// Let every thread pass from now on.
    pub fn open(&self) {
        let mut state = self.state.lock();
        state.passes = None;
        state.shut = false;
        self.changed.notify_all();
    }

    /// Keep every thread from it.
    pub fn shut(&self) {
        self.state.lock().shut = true;
    }

    /// Keep the thread that calls this from it: for what's done on
    /// another.
    pub fn keep_this_thread_out(&self) {
        self.state.lock().kept_from = Some(thread::current().id());
    }

    /// Let the thread that calls this pass at once, held or not: for what's
    /// done on others held meanwhile.
    pub fn let_this_thread_by(&self) {
        self.state.lock().let_by = Some(thread::current().id());
    }

    /// Let `count` more threads pass, held as it is.
    pub fn let_through(&self, count: usize) {
        let mut state = self.state.lock();
        if let Some(passes) = &mut state.passes {
            *passes += count;
        }
        self.changed.notify_all();
    }

    /// Pass it: at once while it's open, else once it's let.
    pub fn pass(&self) {
        let mut state = self.state.lock();
        let this = Some(thread::current().id());
        if state.shut || state.kept_from == this {
            state.broken = true;
            self.changed.notify_all();
            panic!("came to a gate it's kept from");
        }
        if state.let_by == this {
            return;
        }
        state.waiting += 1;
        self.changed.notify_all();
        while state.passes == Some(0) {
            self.changed.wait(&mut state);
        }
        if let Some(passes) = &mut state.passes {
            *passes -= 1;
        }
        state.waiting -= 1;
        state.passed += 1;
        self.changed.notify_all();
    }

    /// Wait till `count` threads wait at it.
    pub fn until_waiting(&self, count: usize) {
        self.until(|state| state.waiting >= count);
    }

    /// Wait till `count` threads in all went through.
    pub fn until_passed(&self, count: usize) {
        self.until(|state| state.passed >= count);
    }

    fn until(&self, done: impl Fn(&GateState) -> bool) {
        let mut state = self.state.lock();
        while !done(&state) {
            assert!(!state.broken, "a thread came to a gate it's kept from");
            self.changed.wait(&mut state);
        }
    }

    /// How many threads wait at it now.
    pub fn waiting(&self) -> usize {
        self.state.lock().waiting
    }

    /// How many threads went through.
    pub fn passed(&self) -> usize {
        self.state.lock().passed
    }
}

/// Rung by a thread each time it publishes something a test may look
/// at. A test waits for what it wants by looking, and looking again each
/// time it rings, so that no ring between its look and its wait is
/// missed.
#[derive(Default)]
pub struct News {
    rung: Mutex<u64>,
    ringing: Condvar,
}

impl News {
    pub fn ring(&self) {
        *self.rung.lock() += 1;
        self.ringing.notify_all();
    }

    /// How many times it rang: to wait for the next ring after.
    pub fn seen(&self) -> u64 {
        *self.rung.lock()
    }

    /// Wait till it rings after it had rung `seen` times.
    pub fn wait_past(&self, seen: u64) {
        let mut rung = self.rung.lock();
        while *rung == seen {
            self.ringing.wait(&mut rung);
        }
    }

    /// Wait till `done`, looked at now and again each time it rings.
    pub fn until(&self, mut done: impl FnMut() -> bool) {
        loop {
            let seen = self.seen();
            if done() {
                return;
            }
            self.wait_past(seen);
        }
    }
}

#[path = "tests/waiting.rs"]
mod tests;
