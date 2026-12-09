//! Events, sent from the threads they happen on to whoever reads them,
//! never more than so many waiting: a device saying more than is read
//! can't have it held without end. How what sends them ended, the last,
//! always gets there.

use std::sync::{Arc, Mutex};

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
        let Some(sender) = lock(&self.0).take() else {
            return false;
        };
        // A sender of its own has room for one, however many wait.
        sender.clone().try_send(event).is_ok()
    }
}

impl<T> Clone for Events<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

#[cfg(test)]
#[path = "tests/events.rs"]
mod tests;
