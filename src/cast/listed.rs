//! The devices that a search has found, and the news that they changed.
//!
//! The protocol crates send each change of their devices, but they keep no
//! list. [`Listed`] keeps it. A [`Bell`] tells [`Casting`](super::Casting) to
//! read the lists again.

use std::io;
use std::sync::Arc;
use std::thread;

use futures::executor::block_on;
use network::events::{Events, News, Receiver, events};
use network::{Devices, Found, Identified};
use parking_lot::Mutex;

use crate::hooks::changed as a_change;

/// The bell rang.
pub struct Rang;

/// Not yet heard, it says all that a later one does.
impl News for Rang {
    fn is_about_the_same(&self, _: &Self) -> bool {
        true
    }

    fn then(self, newer: Self) -> Option<Self> {
        Some(newer)
    }
}

/// Tells that the devices of a protocol changed.
///
/// All clones ring the same bell. If it rings many times before someone hears
/// it, they hear it once.
#[derive(Clone)]
pub struct Bell(Events<Rang>);

impl Bell {
    /// Creates a bell. The receiver gets a message after it rang.
    pub fn new() -> (Self, Receiver<Rang>) {
        let (rings, rung) = events();
        (Self(rings), rung)
    }

    /// Rings the bell.
    pub fn ring(&self) {
        self.0.tell(Rang);
    }
}

/// The devices that a search has found.
///
/// All clones share one list.
pub struct Listed<D>(Arc<Mutex<Devices<D>>>);

impl<D> Clone for Listed<D> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<D> Default for Listed<D> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<D: Clone + Identified> Listed<D> {
    /// Returns all devices.
    pub fn all(&self) -> Vec<D> {
        self.0.lock().iter().cloned().collect()
    }

    /// Returns the device with this `id`, if it is there now.
    pub fn get(&self, id: &str) -> Option<D> {
        self.0.lock().get(id).cloned()
    }
}

impl<D: Identified + Send + 'static> Listed<D> {
    /// Keeps the list as the news in `found` says, and calls `changed` after
    /// each piece of news.
    ///
    /// This happens on a thread with the name `thread`, which ends with the
    /// search.
    ///
    /// # Errors
    ///
    /// Returns an error if the thread cannot start.
    pub fn follow(
        &self,
        thread: &str,
        mut found: Receiver<Found<D>>,
        changed: impl Fn() + Send + 'static,
    ) -> io::Result<()> {
        let listed = self.clone();
        thread::Builder::new()
            .name(thread.into())
            .spawn(move || {
                while let Some(news) = block_on(found.recv()) {
                    listed.0.lock().take(news);
                    changed();
                    a_change();
                }
            })
            .map(drop)
    }
}

#[cfg(test)]
#[path = "tests/listed_hooks.rs"]
mod hooks;

#[cfg(test)]
#[path = "tests/listed.rs"]
mod tests;
