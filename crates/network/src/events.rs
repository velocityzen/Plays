//! A channel for events, with a limit on how many can wait.
//!
//! A device can send more events than the program reads. To protect the
//! memory, new events are discarded while too many wait. The last event says
//! how the source ended, so it always arrives.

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

/// The number of events that can wait. The last event does not count.
pub const MAX_WAITING: usize = 64;

/// The sending side of the channel. You can clone it.
///
/// While [`MAX_WAITING`] events wait, new events are discarded. After the
/// last event, no more events are sent.
pub struct Events<T>(Arc<Mutex<Option<Sender<T>>>>);

/// Creates a channel for events. The receiver ends after the last event.
pub fn events<T>() -> (Events<T>, Receiver<T>) {
    // A sender has a place of its own past the channel's buffer.
    let (sender, receiver) = channel(MAX_WAITING - 1);
    (Events(Arc::new(Mutex::new(Some(sender)))), receiver)
}

impl<T> Events<T> {
    /// Sends `event`.
    ///
    /// Returns `false` if the event was discarded. This happens when too many
    /// events wait, when the last event was already sent, or when the receiver
    /// is gone.
    pub fn send(&self, event: T) -> bool {
        lock(&self.0)
            .as_mut()
            .is_some_and(|sender| sender.try_send(event).is_ok())
    }

    /// Sends `event` as the last event, no matter how many events wait.
    ///
    /// Returns `false` if a last event was already sent, or if the receiver is
    /// gone.
    pub fn last(&self, event: T) -> bool {
        // Held till it's sent: once they ended (`ended`), it's there.
        let mut sender = lock(&self.0);
        let Some(sender) = sender.take() else {
            return false;
        };
        // A sender of its own has room for one, however many wait.
        sender.clone().try_send(event).is_ok()
    }

    /// Returns `true` if the last event was sent.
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

/// Waits for the next event on this thread, without a time limit.
///
/// Returns `None` after the last event, or when all senders are gone.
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

/// Waits for the first event that `wanted` accepts, and discards the events
/// before it.
///
/// There is no time limit. Returns `None` if the events end first.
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
