//! A test's hooks into the speakers: fake receivers, as if found.

use std::net::Ipv4Addr;
use std::sync::Arc;

use parking_lot::Mutex;

use super::{Follower, Hooks, SpeakerFormats, Speakers};
use crate::cast::Pairings;
use crate::files::Folder;

/// A test's hooks: its fakes, which it may change.
#[derive(Default)]
pub(crate) struct Hooked {
    fakes: Mutex<Vec<airplay::Device>>,
}

impl Hooks for Hooked {
    /// The test's fakes, as they are now.
    fn found(&self) -> Vec<airplay::Device> {
        self.fakes.lock().clone()
    }
}

impl Speakers {
    /// These fake receivers, as if found; the formats they play in kept
    /// while the test runs.
    pub fn with(fakes: Vec<airplay::Device>, pairings: Arc<Pairings>) -> Self {
        Self {
            browser: None,
            found: Mutex::default(),
            pairings,
            formats: Arc::new(SpeakerFormats::load(&Folder::default())),
            volumes: Arc::default(),
            held: Mutex::default(),
            follower: Follower::default(),
            hooks: Hooked {
                fakes: Mutex::new(fakes),
            },
            asked: Mutex::default(),
            asked_at: Ipv4Addr::LOCALHOST,
        }
    }

    /// The port its speakers ask at, on this computer's loopback, as a
    /// speaker finds it advertised: 0 till one was played through.
    pub fn remote_port(&self) -> u16 {
        (self.asked.lock().as_ref()).map_or(0, |asked| asked.remote.port())
    }

    /// These, keeping the formats they play in in `formats`.
    pub fn keeping(self, formats: Arc<SpeakerFormats>) -> Self {
        Self { formats, ..self }
    }

    /// These are found now instead.
    pub fn set_fakes(&self, fakes: Vec<airplay::Device>) {
        *self.hooks.fakes.lock() = fakes;
    }
}
