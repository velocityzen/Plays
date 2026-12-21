//! The AirPlay TVs that couldn't play a file as it is, kept in the app's
//! folder (`airplay-hls-only.json`) by the TV's id: each is given HLS from
//! then on. Without a folder, as in tests, they're kept while the app runs.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use parking_lot::Mutex;

use crate::files::{self, Folder};

const FILE: &str = "airplay-hls-only.json";

#[derive(Default)]
pub struct HlsOnly {
    file: Option<PathBuf>,
    ids: Mutex<BTreeSet<String>>,
}

impl HlsOnly {
    /// Those kept in `folder`: none if there's no file, or it can't be
    /// read, in which case it's saved over once there's one to keep.
    pub fn load(folder: &Folder) -> Self {
        let file = folder.file(FILE);
        let ids = file
            .as_ref()
            .and_then(|path| {
                let text = fs::read_to_string(path).ok()?;
                serde_json::from_str(&text)
                    .inspect_err(|err| log::warn!("ignoring {}: {err}", path.display()))
                    .ok()
            })
            .unwrap_or_default();
        Self {
            file,
            ids: Mutex::new(ids),
        }
    }

    /// Whether TV `id` is given HLS alone.
    pub fn contains(&self, id: &str) -> bool {
        self.ids.lock().contains(id)
    }

    /// TV `id` couldn't play a file as it is: it's given HLS from now on.
    pub fn add(&self, id: &str) {
        let mut ids = self.ids.lock();
        if !ids.insert(id.to_owned()) {
            return;
        }
        let Some(path) = &self.file else {
            return;
        };
        let result = serde_json::to_string_pretty(&*ids)
            .map_err(std::io::Error::from)
            .and_then(|json| files::write_whole(path, json.as_bytes()));
        if let Err(err) = result {
            log::warn!("could not save {}: {err}", path.display());
        }
    }
}

#[cfg(test)]
#[path = "tests/hls_only.rs"]
mod tests;
