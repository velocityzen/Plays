//! Events, sent from the threads they happen on to whoever reads them,
//! never more than so many waiting: a device saying more than is read
//! can't have it held without end. How what sends them ended, the last,
//! always gets there. A test's thread, with nothing else to do, waits
//! for the next (`wait`, with the `testing` feature).

#[cfg(any(test, feature = "testing"))]
use std::future::Future;
#[cfg(any(test, feature = "testing"))]
use std::pin::Pin;
use std::sync::{Arc, Mutex};
#[cfg(any(test, feature = "testing"))]
use std::task::{Context, Poll, Wake, Waker};
#[cfg(any(test, feature = "testing"))]
use std::thread::{self, Thread};

pub use futures_channel::mpsc::Receiver;
use futures_channel::mpsc::{Sender, channel};

use crate::lock;

/// The most events waiting to be read, but the last.
pub const MOST_WAITING: usize = 64;

/// Where events are sent from, by any of its clones: past `MOST_WAITING`
/// waiting, those sent are let go of till some are read, but the last,
/// after which none are sent.
pub struct Events<T>(Arc<Mutex<Option<Sender<T>>>>);

/// Events to send, and where they're read, which ends after the last.
pub fn events<T>() -> (Events<T>, Receiver<T>) {
    // A sender has a place of its own past the channel's buffer.
    let (sender, receiver) = channel(MOST_WAITING - 1);
    (Events(Arc::new(Mutex::new(Some(sender)))), receiver)
}

impl<T> Events<T> {
    /// Send `event`, unless `MOST_WAITING` are waiting, the last was sent
    /// or nothing reads them anymore: whether it was.
    pub fn send(&self, event: T) -> bool {
        lock(&self.0)
            .as_mut()
            .is_some_and(|sender| sender.try_send(event).is_ok())
    }

    /// Send `event` as the last, however many are waiting: how what sends
    /// them ended, which isn't to be lost. None are sent after it: whether
    /// it was, and not another before it, nor nothing reads them.
    pub fn last(&self, event: T) -> bool {
        // Held till it's sent: once they ended (`ended`), it's there.
        let mut sender = lock(&self.0);
        let Some(sender) = sender.take() else {
            return false;
        };
        // A sender of its own has room for one, however many wait.
        sender.clone().try_send(event).is_ok()
    }

    /// Whether the last was sent, there to be read by then.
    pub fn ended(&self) -> bool {
        lock(&self.0).is_none()
    }
}

impl<T> Clone for Events<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

/// Wakes the thread waiting for an event.
#[cfg(any(test, feature = "testing"))]
struct Unpark(Thread);

#[cfg(any(test, feature = "testing"))]
impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

/// The next event, waited for as long as it takes, on this thread: `None`
/// once the last is read, or nothing is left to send them.
#[cfg(any(test, feature = "testing"))]
pub fn wait<T>(receiver: &mut Receiver<T>) -> Option<T> {
    let waker = Waker::from(Arc::new(Unpark(thread::current())));
    let mut context = Context::from_waker(&waker);
    let mut next = receiver.recv();
    loop {
        match Pin::new(&mut next).poll(&mut context) {
            Poll::Ready(event) => return event.ok(),
            // Woken as one comes, or for nothing, it looks again.
            Poll::Pending => thread::park(),
        }
    }
}

/// The first event `wanted` picks, those before it let go of, waited for
/// as long as it takes: `None` if they end first.
#[cfg(any(test, feature = "testing"))]
pub fn wait_for<T>(receiver: &mut Receiver<T>, mut wanted: impl FnMut(&T) -> bool) -> Option<T> {
    while let Some(event) = wait(receiver) {
        if wanted(&event) {
            return Some(event);
        }
    }
    None
}

#[cfg(test)]
#[path = "tests/events.rs"]
mod tests;
