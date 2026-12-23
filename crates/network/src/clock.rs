//! The time, as the system tells it or, in tests, as a test steps it.
//! What decides by the time takes a clock, the system's in the app, and a
//! test steps its own, so a busy machine doesn't change what's decided. A
//! thread that waits for a time waits on the clock too (`wait_until`,
//! `sleep_until`), and one that waits for a message, on a channel of the
//! clock's (`channel`): on the system's, that long; on one a test steps,
//! till it's stepped there.
//!
//! Outside tests (the `testing` feature), a clock is the system's alone
//! and holds nothing: it reads `Instant::now()`, and its waits are a plain
//! sleep, a `Stop`'s wait and a channel's `recv_timeout`.

#[cfg(any(test, feature = "testing"))]
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError, SendError, TryIter, TryRecvError, TrySendError};
use std::thread;
use std::time::{Duration, Instant};

use crate::sync::Stop;
#[cfg(any(test, feature = "testing"))]
use crate::sync::Watched;

/// The system's time, or, in tests, one a test steps. Clones read the
/// same time.
#[derive(Clone, Debug, Default)]
pub struct Clock {
    /// Where a test has stepped it to: none for the system's.
    #[cfg(any(test, feature = "testing"))]
    stepped: Option<Arc<Watched<Stepped>>>,
}

/// A clock a test steps: where it's stepped to, how many threads wait on
/// it, how many of them have looked at it since it was last stepped or
/// woken, and how many times it has been.
#[cfg(any(test, feature = "testing"))]
#[derive(Debug)]
struct Stepped {
    at: Instant,
    waiting: usize,
    looked: usize,
    woken: u64,
    /// How many deadlines have been started on it.
    deadlines: usize,
}

impl Clock {
    /// The system's.
    pub fn system() -> Self {
        Self::default()
    }

    /// The time now.
    #[inline]
    pub fn now(&self) -> Instant {
        #[cfg(any(test, feature = "testing"))]
        if let Some(stepped) = &self.stepped {
            return stepped.lock().at;
        }
        Instant::now()
    }

    /// Wait till it reads `at` or later, or till `stop` is told, whichever
    /// comes first: whether it was told. The system's waits as long as is
    /// left. One a test steps waits till it's stepped there, or till it's
    /// woken (`wake`) after `stop` is told.
    #[inline]
    pub fn wait_until(&self, at: Instant, stop: &Stop) -> bool {
        #[cfg(any(test, feature = "testing"))]
        if let Some(stepped) = &self.stepped {
            wait(stepped, |state| state.at >= at || stop.stopped());
            return stop.stopped();
        }
        let left = at.saturating_duration_since(Instant::now());
        if left.is_zero() {
            stop.stopped()
        } else {
            stop.wait(left)
        }
    }

    /// Wait till it reads `at` or later: on the system's, sleep as long as
    /// is left.
    #[inline]
    pub fn sleep_until(&self, at: Instant) {
        #[cfg(any(test, feature = "testing"))]
        if let Some(stepped) = &self.stepped {
            wait(stepped, |state| state.at >= at);
            return;
        }
        if let Some(left) = at.checked_duration_since(Instant::now()) {
            thread::sleep(left);
        }
    }

    /// Wake the threads waiting on it to look again at what else they wait
    /// for: whether they were told to stop, or a message came. The
    /// system's has nothing to wake, as a `Stop` and a channel wake those
    /// waiting on them.
    #[inline]
    pub fn wake(&self) {
        #[cfg(any(test, feature = "testing"))]
        if let Some(stepped) = &self.stepped {
            stepped.lock().stir();
        }
    }
}

#[cfg(any(test, feature = "testing"))]
impl Stepped {
    /// Have those waiting look again.
    fn stir(&mut self) {
        self.woken += 1;
        self.looked = 0;
    }
}

#[cfg(any(test, feature = "testing"))]
impl Clock {
    /// One that reads `at` till it's stepped, and goes on only as far as
    /// it's stepped: for a test.
    pub fn stepped(at: Instant) -> Self {
        let stepped = Stepped {
            at,
            waiting: 0,
            looked: 0,
            woken: 0,
            deadlines: 0,
        };
        Self {
            stepped: Some(Arc::new(Watched::new(stepped))),
        }
    }

    /// Step it on by `by`, and its clones with it, waking those waiting on
    /// it. The system's goes on of its own, and isn't stepped.
    pub fn step(&self, by: Duration) {
        if let Some(stepped) = &self.stepped {
            let mut stepped = stepped.lock();
            stepped.at += by;
            stepped.stir();
        }
    }

    /// How many threads wait on it now: none on the system's.
    pub fn waiting(&self) -> usize {
        self.stepped
            .as_ref()
            .map_or(0, |stepped| stepped.lock().waiting)
    }

    /// Once `count` threads, or more, wait on it with nothing left to do,
    /// however long that takes: one it was stepped or woken for since
    /// counts only once it waits again. At once on the system's, which
    /// nothing waits on.
    pub fn until_waiting(&self, count: usize) {
        if let Some(stepped) = &self.stepped {
            drop(stepped.wait_until(|state| state.looked >= count));
        }
    }

    /// Note a deadline started on it: for a test that steps it only once
    /// what the deadline times is under way.
    pub(crate) fn note_deadline(&self) {
        if let Some(stepped) = &self.stepped {
            stepped.lock().deadlines += 1;
        }
    }

    /// How many deadlines have been started on it: none on the system's.
    pub fn deadlines(&self) -> usize {
        self.stepped
            .as_ref()
            .map_or(0, |stepped| stepped.lock().deadlines)
    }

    /// Once `count` deadlines, or more, have been started on it, however
    /// long that takes: at once on the system's, which counts none.
    pub fn until_deadlines(&self, count: usize) {
        if let Some(stepped) = &self.stepped {
            drop(stepped.wait_until(|state| state.deadlines >= count));
        }
    }
}

/// Wait on a clock a test steps till `ready` holds of it, looked at anew
/// each time it's stepped or woken, and counted among those waiting
/// meanwhile: at once, and not counted, if it holds already.
#[cfg(any(test, feature = "testing"))]
fn wait(stepped: &Watched<Stepped>, mut ready: impl FnMut(&Stepped) -> bool) {
    let mut waits = 0;
    loop {
        let woken = {
            let mut state = stepped.lock();
            if ready(&state) {
                state.waiting -= waits;
                return;
            }
            state.waiting += 1 - waits;
            waits = 1;
            state.looked += 1;
            state.woken
        };
        drop(stepped.wait_until(|state| state.woken != woken));
    }
}

/// A channel whose receiver waits for a message on `clock`: as `mpsc`'s
/// does on the system's, and on one a test steps, till it's stepped as
/// far as it waits, or a message comes, or the senders are gone.
pub fn channel<T>(clock: &Clock) -> (Sender<T>, Receiver<T>) {
    let (sender, receiver) = mpsc::channel();
    let sender = Sender {
        sender,
        #[cfg(any(test, feature = "testing"))]
        waking: Waking(clock.clone()),
    };
    (sender, Receiver::new(receiver, clock))
}

/// As `channel`, holding `bound` messages at most.
pub fn sync_channel<T>(bound: usize, clock: &Clock) -> (SyncSender<T>, Receiver<T>) {
    let (sender, receiver) = mpsc::sync_channel(bound);
    let sender = SyncSender {
        sender,
        #[cfg(any(test, feature = "testing"))]
        waking: Waking(clock.clone()),
    };
    (sender, Receiver::new(receiver, clock))
}

/// Where a `channel`'s messages are sent from, by any of its clones.
pub struct Sender<T> {
    sender: mpsc::Sender<T>,
    #[cfg(any(test, feature = "testing"))]
    waking: Waking,
}

impl<T> Sender<T> {
    /// Send `message`, as `mpsc`'s sender does.
    #[inline]
    pub fn send(&self, message: T) -> Result<(), SendError<T>> {
        let sent = self.sender.send(message);
        #[cfg(any(test, feature = "testing"))]
        self.waking.0.wake();
        sent
    }
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        Self {
            sender: self.sender.clone(),
            #[cfg(any(test, feature = "testing"))]
            waking: self.waking.clone(),
        }
    }
}

/// Where a `sync_channel`'s messages are sent from.
pub struct SyncSender<T> {
    sender: mpsc::SyncSender<T>,
    #[cfg(any(test, feature = "testing"))]
    waking: Waking,
}

impl<T> SyncSender<T> {
    /// Send `message` if there's room, as `mpsc`'s sender does.
    #[inline]
    pub fn try_send(&self, message: T) -> Result<(), TrySendError<T>> {
        let sent = self.sender.try_send(message);
        #[cfg(any(test, feature = "testing"))]
        self.waking.0.wake();
        sent
    }
}

/// Where a channel's messages are taken.
pub struct Receiver<T> {
    receiver: mpsc::Receiver<T>,
    #[cfg(any(test, feature = "testing"))]
    clock: Clock,
}

impl<T> Receiver<T> {
    #[cfg_attr(
        not(any(test, feature = "testing")),
        expect(unused_variables, reason = "a clock is the system's alone")
    )]
    fn new(receiver: mpsc::Receiver<T>, clock: &Clock) -> Self {
        Self {
            receiver,
            #[cfg(any(test, feature = "testing"))]
            clock: clock.clone(),
        }
    }

    /// The next message, waited for `within` at most on the clock: as
    /// `mpsc`'s `recv_timeout` does on the system's.
    #[inline]
    pub fn recv_within(&self, within: Duration) -> Result<T, RecvTimeoutError> {
        #[cfg(any(test, feature = "testing"))]
        if let Some(stepped) = &self.clock.stepped {
            let until = stepped.lock().at.checked_add(within);
            return recv_stepped(&self.receiver, stepped, until);
        }
        self.receiver.recv_timeout(within)
    }

    /// The next message, waited for till `within` past `read`, a time the
    /// caller read off the clock a moment ago: on the system's, `within`
    /// from now, as `mpsc`'s `recv_timeout`. On one a test steps, a step
    /// made since `read` isn't missed.
    #[cfg_attr(
        not(any(test, feature = "testing")),
        expect(unused_variables, reason = "the system's clock goes on from now")
    )]
    #[inline]
    pub fn recv_within_from(&self, read: Instant, within: Duration) -> Result<T, RecvTimeoutError> {
        #[cfg(any(test, feature = "testing"))]
        if let Some(stepped) = &self.clock.stepped {
            return recv_stepped(&self.receiver, stepped, read.checked_add(within));
        }
        self.receiver.recv_timeout(within)
    }

    /// The next message, if one is there.
    #[inline]
    pub fn try_recv(&self) -> Result<T, TryRecvError> {
        self.receiver.try_recv()
    }

    /// The messages there now.
    #[inline]
    pub fn try_iter(&self) -> TryIter<'_, T> {
        self.receiver.try_iter()
    }
}

/// The next message on `receiver`, waited for till `until` on a clock a
/// test steps, which a message sent, or the last sender going, wakes: for
/// as long as it takes, with none.
#[cfg(any(test, feature = "testing"))]
fn recv_stepped<T>(
    receiver: &mpsc::Receiver<T>,
    stepped: &Watched<Stepped>,
    until: Option<Instant>,
) -> Result<T, RecvTimeoutError> {
    let over = |state: &Stepped| until.is_some_and(|until| state.at >= until);
    loop {
        // Read before it looks: what's sent after wakes it.
        let woken = stepped.lock().woken;
        match receiver.try_recv() {
            Ok(message) => return Ok(message),
            Err(TryRecvError::Disconnected) => return Err(RecvTimeoutError::Disconnected),
            Err(TryRecvError::Empty) if over(&stepped.lock()) => {
                return Err(RecvTimeoutError::Timeout);
            }
            Err(TryRecvError::Empty) => {}
        }
        wait(stepped, |state| over(state) || state.woken != woken);
    }
}

/// Wakes those waiting on a clock a test steps, as a message is sent, and
/// once it's dropped: a sender's, after the sender itself, so a receiver
/// waiting finds it gone.
#[cfg(any(test, feature = "testing"))]
#[derive(Clone)]
struct Waking(Clock);

#[cfg(any(test, feature = "testing"))]
impl Drop for Waking {
    fn drop(&mut self) {
        self.0.wake();
    }
}

#[cfg(test)]
#[path = "tests/clock.rs"]
mod tests;
