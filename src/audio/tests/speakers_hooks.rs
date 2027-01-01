//! A test's hooks into the speakers: fake receivers, as if found.

use std::net::Ipv4Addr;
use std::sync::Arc;

use airplay::StreamsKeeper;
use parking_lot::Mutex;

use super::{Follower, Listed, SpeakerFormats, Speakers};
use crate::cast::Pairings;
use crate::files::Folder;

impl Speakers {
    /// These fake receivers, as if found; the formats they play in kept
    /// while the test runs.
    pub fn with(fakes: Vec<airplay::Device>, pairings: Arc<Pairings>) -> Self {
        Self {
            _browser: None,
            found: Listed::of(fakes),
            pairings,
            formats: Arc::new(SpeakerFormats::load(&Folder::default())),
            volumes: Arc::default(),
            held: Mutex::default(),
            follower: Follower::default(),
            asked: Mutex::default(),
            streams: Arc::default(),
            asked_at: Ipv4Addr::LOCALHOST,
        }
    }

    /// The port its speakers ask at, on this computer's loopback, as a
    /// speaker finds it advertised: 0 till one was played through.
    pub fn remote_port(&self) -> u16 {
        (self.asked.lock().as_ref()).map_or(0, |asked| asked.remote.port())
    }

    /// The tokens by which speakers ask the streams there are.
    pub fn tokens(&self) -> Vec<u32> {
        self.streams.with(|streams| streams.tokens().collect())
    }

    /// These, keeping the formats they play in in `formats`.
    pub fn keeping(self, formats: Arc<SpeakerFormats>) -> Self {
        Self { formats, ..self }
    }

    /// These are found now instead.
    pub fn set_fakes(&self, fakes: Vec<airplay::Device>) {
        self.found.set(fakes);
    }
}
