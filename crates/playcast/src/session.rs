//! What senders did, as the window shows it: who connected, the PIN shown
//! while one pairs, what it was told to play, and what it does with it.
//! The receivers' and the player's threads change it, and each change
//! nudges the window to draw it again.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use airplay::receiver::{Heard, Start, Told};
use futures::channel::mpsc::UnboundedSender;
use plist::Value;

use crate::loader::Playback;
use crate::screen::Screen;

/// What senders did.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Session {
    /// The connections open.
    pub connections: usize,
    /// The PIN or code it shows, while a sender pairs.
    pub pin: Option<String>,
    /// The sender in a session, as it says: its name and id.
    pub sender: Option<String>,
    /// What it was told to play, the first queued playing.
    pub queue: Vec<Item>,
    /// The rate it was told to play at.
    pub rate: f64,
    /// Whether it was told a rate since it was told what to play.
    pub rated: bool,
    /// What it does with what plays, as its player shows it.
    pub playback: Option<Playback>,
    /// How many players it started: what one shows is shown while it's
    /// the last.
    pub players: u64,
    /// What the last shows and plays.
    pub screen: Option<Shared>,
}

/// A player's screen, the same one while it's the same player's.
#[derive(Clone)]
pub struct Shared(pub Arc<Screen>);

impl PartialEq for Shared {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Screen")
    }
}

/// What it was told to play.
#[derive(Clone, PartialEq, Debug)]
pub struct Item {
    /// The sender's id for it, on the queue.
    pub uuid: Option<String>,
    pub url: String,
    /// Where it was told to go in it: where to start, then where to seek.
    pub position: Start,
}

impl Session {
    /// What plays: the first queued.
    pub fn playing(&self) -> Option<&Item> {
        self.queue.first()
    }

    /// Take in what a receiver heard.
    pub fn heard(&mut self, heard: &Heard) {
        match heard {
            Heard::Connected => self.connections += 1,
            Heard::Closed => {
                self.connections = self.connections.saturating_sub(1);
                // A sender that gave up pairing leaves; one that paired
                // was let in.
                if self.connections == 0 {
                    self.pin = None;
                }
            }
            Heard::ShowPin(pin) => self.pin = Some(pin.clone()),
            Heard::Paired(_) => self.pin = None,
            Heard::Request(request) if request.method == "SETUP" => {
                let setup = request.dictionary();
                let said = |key: &str| setup.get(key).and_then(Value::as_string);
                if let Some(name) = said("name") {
                    self.sender = Some(match said("deviceID") {
                        Some(id) => format!("{name} ({id})"),
                        None => name.to_owned(),
                    });
                }
            }
            Heard::Told(told) => self.told(told),
            Heard::EventsClosed => self.sender = None,
            _ => {}
        }
    }

    fn told(&mut self, told: &Told) {
        match told {
            Told::Play { url, start, rate } => {
                self.queue = vec![Item {
                    uuid: None,
                    url: url.clone(),
                    position: *start,
                }];
                self.rate = *rate;
                self.rated = true;
            }
            Told::Queue { uuid, url, start } => {
                if self.queue.is_empty() {
                    self.rate = 0.0;
                    self.rated = false;
                }
                self.queue.push(Item {
                    uuid: Some(uuid.clone()),
                    url: url.clone(),
                    position: Start::Seconds(*start),
                });
            }
            Told::Unqueue { uuid } => {
                self.queue
                    .retain(|item| item.uuid.is_none() || item.uuid != *uuid);
            }
            Told::Rate(rate) => {
                self.rate = *rate;
                self.rated = true;
            }
            // Only the item playing goes anywhere.
            Told::Seek { item, to } => {
                if let Some(playing) = self.queue.first_mut()
                    && (item.is_none() || playing.uuid == *item)
                {
                    playing.position = Start::Seconds(*to);
                }
            }
            Told::Stop => {
                self.queue.clear();
                self.rate = 0.0;
                self.rated = false;
            }
            Told::Asked => {}
        }
    }
}

/// What the window shows, changed from other threads: each change nudges
/// it to draw again.
pub struct Shown<T> {
    value: Mutex<T>,
    nudge: UnboundedSender<()>,
}

impl<T: Clone> Shown<T> {
    pub fn new(value: T, nudge: UnboundedSender<()>) -> Arc<Self> {
        Arc::new(Self {
            value: Mutex::new(value),
            nudge,
        })
    }

    /// As it is now.
    pub fn get(&self) -> T {
        self.lock().clone()
    }

    /// Change it with `change`, and nudge the window.
    pub fn change<R>(&self, change: impl FnOnce(&mut T) -> R) -> R {
        let changed = change(&mut self.lock());
        // Gone once the window is.
        let _ = self.nudge.unbounded_send(());
        changed
    }

    fn lock(&self) -> MutexGuard<'_, T> {
        self.value.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
#[path = "tests/session.rs"]
mod tests;
