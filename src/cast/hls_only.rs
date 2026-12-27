//! The AirPlay TVs that cannot play a file as it is.
//!
//! They get HLS (HTTP Live Streaming, which is media in short segments with a
//! playlist) for every file. Their ids are stored in `airplay-hls-only.json`
//! in the app folder. Without a folder, as in tests, they stay in memory while
//! the app runs.

use std::collections::BTreeSet;
use std::path::PathBuf;

use parking_lot::Mutex;

use crate::files::{self, Folder};

const FILE: &str = "airplay-hls-only.json";

/// The ids of the TVs that get only HLS.
#[derive(Default)]
pub struct HlsOnly {
    file: Option<PathBuf>,
    ids: Mutex<BTreeSet<String>>,
}

impl HlsOnly {
    /// Loads the ids from `folder`.
    ///
    /// If the file does not exist or cannot be read, there are none. An
    /// unreadable file is kept with the suffix `.bad`.
    pub fn load(folder: &Folder) -> Self {
        let file = folder.file(FILE);
        let ids = file.as_deref().map(files::read_json).unwrap_or_default();
        Self {
            file,
            ids: Mutex::new(ids),
        }
    }

    /// Returns `true` if the TV with this id gets only HLS.
    pub fn contains(&self, id: &str) -> bool {
        self.ids.lock().contains(id)
    }

    /// Adds a TV that did not play a file as it is. It gets only HLS from now
    /// on.
    pub fn add(&self, id: &str) {
        let mut ids = self.ids.lock();
        if ids.insert(id.to_owned()) {
            files::save_json(self.file.as_deref(), &*ids, None);
        }
    }
}

#[cfg(test)]
#[path = "tests/hls_only.rs"]
mod tests;
