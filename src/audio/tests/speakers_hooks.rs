//! A test's hooks into the speakers: fake receivers, as if found.

use std::net::Ipv4Addr;
use std::sync::Arc;

use parking_lot::Mutex;

use super::{Hooks, SpeakerFormats, Speakers};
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
            hooks: Hooked {
                fakes: Mutex::new(fakes),
            },
            remote: airplay::Remote::start_at(Ipv4Addr::LOCALHOST)
                .ok()
                .map(Arc::new),
            _advert: None,
        }
    }

    /// The port its speakers ask at, on this computer's loopback: as a
    /// speaker finds it advertised.
    pub fn remote_port(&self) -> u16 {
        self.remote.as_ref().map_or(0, |remote| remote.port())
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
