//! A clock that tests can control.
//!
//! Code that depends on the time takes a [`Clock`]. The application passes the
//! clock of the system. A test passes its own clock and moves it forward, so a
//! slow computer does not change the result.
//!
//! A thread can wait on the clock with [`Clock::wait_until`] and
//! [`Clock::sleep_until`], or wait for a message on a [`channel`] that uses
//! the clock.
//!
//! Without the `testing` feature, a clock adds no cost. It reads
//! [`Instant::now`], and its waits are the normal waits of the system.

use std::io;
use std::sync::mpsc::{self, RecvTimeoutError, SendError, TryIter, TryRecvError, TrySendError};
#[cfg(any(test, feature = "testing"))]
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use crate::sync::Stop;
#[cfg(any(test, feature = "testing"))]
use crate::sync::Watched;

/// The time of the system, or a time that a test controls. All clones show the
/// same time.
#[derive(Clone, Debug, Default)]
pub struct Clock {
    /// Where a test has stepped it to: none for the system's.
    #[cfg(any(test, feature = "testing"))]
    stepped: Option<Arc<Watched<Stepped>>>,
}

/// A clock a test steps: where it's stepped to, how many threads wait on
/// it, how many of them have looked at it since it was last stepped or
/// woken, how many times it has been, and how many waits on it ended.
#[cfg(any(test, feature = "testing"))]
#[derive(Debug)]
struct Stepped {
    at: Instant,
    waiting: usize,
    looked: usize,
    woken: u64,
    ended: usize,
    /// How many deadlines have been started on it.
    deadlines: usize,
    /// Woken as it's stepped or woken, where a thread waits on it and on
    /// more besides (`Clock::sleep`).
    wakers: Vec<Weak<mio::Waker>>,
}

impl Clock {
    /// Returns the clock of the system.
    pub fn system() -> Self {
        Self::default()
    }

    /// Returns the current time.
    #[inline]
    pub fn now(&self) -> Instant {
        #[cfg(any(test, feature = "testing"))]
        if let Some(stepped) = &self.stepped {
            return stepped.lock().at;
        }
        Instant::now()
    }

    /// Waits until the clock reaches `at`, or until `stop` is set.
    ///
    /// Returns `true` if `stop` is set. If a test controls the clock, call
    /// [`wake`](Self::wake) after you set `stop`.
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

    /// Waits until the clock reaches `at`.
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

    /// Wait with `sleep`, which waits for as long as it's given, or less if
    /// something else happens, till the clock reaches `until` at the latest.
    /// It may be back before either.
    ///
    /// On a clock a test steps, `sleep` waits for something else alone: for
    /// one of the clock's wakers (`wakes`) too, so it's back as the clock is
    /// stepped.
    #[inline]
    pub(crate) fn sleep(
        &self,
        until: Option<Instant>,
        sleep: impl FnOnce(Option<Duration>) -> io::Result<()>,
    ) -> io::Result<()> {
        #[cfg(any(test, feature = "testing"))]
        if let Some(stepped) = &self.stepped {
            let Some(until) = until else {
                return sleep(None);
            };
            let woken = {
                let mut state = stepped.lock();
                if state.at >= until {
                    return Ok(());
                }
                state.waiting += 1;
                state.looked += 1;
                state.woken
            };
            let slept = sleep(None);
            let mut state = stepped.lock();
            state.waiting -= 1;
            state.ended += 1;
            // Something else ended it: it waits on the clock no more.
            if state.woken == woken {
                state.looked -= 1;
            }
            return slept;
        }
        sleep(until.map(|until| until.saturating_duration_since(Instant::now())))
    }

    /// Wakes the threads that wait on this clock, so that they look at their
    /// other conditions again.
    ///
    /// The clock of the system does nothing here, because its waits end
    /// without help.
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
        self.wakers.retain(|waker| match waker.upgrade() {
            Some(waker) => waker.wake().is_ok(),
            None => false,
        });
    }
}

#[cfg(any(test, feature = "testing"))]
impl Clock {
    /// Creates a clock for a test. It shows `at`, and moves only when the test
    /// calls [`step`](Self::step).
    pub fn stepped(at: Instant) -> Self {
        let stepped = Stepped {
            at,
            waiting: 0,
            looked: 0,
            woken: 0,
            ended: 0,
            deadlines: 0,
            wakers: Vec::new(),
        };
        Self {
            stepped: Some(Arc::new(Watched::new(stepped))),
        }
    }

    /// Moves the clock forward by `by`, and wakes the threads that wait on it.
    ///
    /// This has no effect on the clock of the system.
    pub fn step(&self, by: Duration) {
        if let Some(stepped) = &self.stepped {
            let mut stepped = stepped.lock();
            stepped.at += by;
            stepped.stir();
        }
    }

    /// Returns the number of threads that wait on this clock now. It is always
    /// zero for the clock of the system.
    pub fn waiting(&self) -> usize {
        self.stepped
            .as_ref()
            .map_or(0, |stepped| stepped.lock().waiting)
    }

    /// Waits until at least `count` threads wait on this clock and have
    /// nothing else to do.
    ///
    /// There is no time limit. A thread that a step or a wake released counts
    /// again only when it waits again. For the clock of the system, this
    /// function returns immediately.
    pub fn until_waiting(&self, count: usize) {
        if let Some(stepped) = &self.stepped {
            drop(stepped.wait_until(|state| state.looked >= count));
        }
    }

    /// Have `waker` woken each time that the clock is stepped or woken, for
    /// as long as there is one.
    pub(crate) fn wakes(&self, waker: &Arc<mio::Waker>) {
        if let Some(stepped) = &self.stepped {
            stepped.lock().wakers.push(Arc::downgrade(waker));
        }
    }

    /// Note a deadline started on it: for a test that steps it only once
    /// what the deadline times is under way.
    pub(crate) fn note_deadline(&self) {
        if let Some(stepped) = &self.stepped {
            stepped.lock().deadlines += 1;
        }
    }

    /// Returns the number of deadlines that were started on this clock. It is
    /// always zero for the clock of the system.
    pub fn deadlines(&self) -> usize {
        self.stepped
            .as_ref()
            .map_or(0, |stepped| stepped.lock().deadlines)
    }

    /// Waits until at least `count` deadlines were started on this clock.
    ///
    /// There is no time limit. For the clock of the system, this function
    /// returns immediately.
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
                state.ended += waits;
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

/// Creates a channel whose receiver measures its waits with `clock`.
///
/// With the clock of the system, it works like [`std::sync::mpsc::channel`].
pub fn channel<T>(clock: &Clock) -> (Sender<T>, Receiver<T>) {
    let (sender, receiver) = mpsc::channel();
    let sender = Sender {
        sender,
        #[cfg(any(test, feature = "testing"))]
        waking: Waking(clock.clone()),
    };
    (sender, Receiver::new(receiver, clock))
}

/// Creates a channel in the same way as [`channel`], which holds at most
/// `bound` messages.
pub fn sync_channel<T>(bound: usize, clock: &Clock) -> (SyncSender<T>, Receiver<T>) {
    let (sender, receiver) = mpsc::sync_channel(bound);
    let sender = SyncSender {
        sender,
        #[cfg(any(test, feature = "testing"))]
        waking: Waking(clock.clone()),
    };
    (sender, Receiver::new(receiver, clock))
}

/// The sending side of a [`channel`]. You can clone it.
pub struct Sender<T> {
    sender: mpsc::Sender<T>,
    #[cfg(any(test, feature = "testing"))]
    waking: Waking,
}

impl<T> Sender<T> {
    /// Sends `message`.
    ///
    /// # Errors
    ///
    /// Returns the message if the receiver is gone.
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

/// The sending side of a [`sync_channel`]. You can clone it.
pub struct SyncSender<T> {
    sender: mpsc::SyncSender<T>,
    #[cfg(any(test, feature = "testing"))]
    waking: Waking,
}

impl<T> SyncSender<T> {
    /// Sends `message` without a wait.
    ///
    /// # Errors
    ///
    /// Returns the message if the channel is full or if the receiver is gone.
    #[inline]
    pub fn try_send(&self, message: T) -> Result<(), TrySendError<T>> {
        let sent = self.sender.try_send(message);
        #[cfg(any(test, feature = "testing"))]
        self.waking.0.wake();
        sent
    }
}

/// The receiving side of a channel.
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

    /// Waits for the next message, for at most the time `within`.
    ///
    /// # Errors
    ///
    /// Returns an error if no message arrives in time, or if the channel is
    /// empty and all senders are gone.
    #[inline]
    pub fn recv_within(&self, within: Duration) -> Result<T, RecvTimeoutError> {
        #[cfg(any(test, feature = "testing"))]
        if let Some(stepped) = &self.clock.stepped {
            let until = stepped.lock().at.checked_add(within);
            return recv_stepped(&self.receiver, stepped, until);
        }
        self.receiver.recv_timeout(within)
    }

    /// Waits for the next message, until the time `within` after `read`.
    ///
    /// Pass a time that you read from the clock a moment ago as `read`. If a
    /// test moves the clock between that moment and this call, the wait takes
    /// the step into account. With the clock of the system, the wait starts
    /// now.
    ///
    /// # Errors
    ///
    /// Returns an error if no message arrives in time, or if the channel is
    /// empty and all senders are gone.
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

    /// Returns the next message if one is there, without a wait.
    ///
    /// # Errors
    ///
    /// Returns an error if the channel is empty.
    #[inline]
    pub fn try_recv(&self) -> Result<T, TryRecvError> {
        self.receiver.try_recv()
    }

    /// Returns an iterator over the messages that are there now.
    #[inline]
    pub fn try_iter(&self) -> TryIter<'_, T> {
        self.receiver.try_iter()
    }
}

/// The next message on `receiver`, waited for till `until` on a clock a
/// test steps, which a message sent, or the last sender going, wakes: for
/// as long as it takes, with none. It looks for one under the clock's lock,
/// in one wait, so it's counted among those waiting as it looks again; and
/// what's sent after it looked wakes it.
#[cfg(any(test, feature = "testing"))]
fn recv_stepped<T>(
    receiver: &mpsc::Receiver<T>,
    stepped: &Watched<Stepped>,
    until: Option<Instant>,
) -> Result<T, RecvTimeoutError> {
    let mut received = Err(RecvTimeoutError::Timeout);
    wait(stepped, |state| match receiver.try_recv() {
        Ok(message) => {
            received = Ok(message);
            true
        }
        Err(TryRecvError::Disconnected) => {
            received = Err(RecvTimeoutError::Disconnected);
            true
        }
        Err(TryRecvError::Empty) => until.is_some_and(|until| state.at >= until),
    });
    received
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
