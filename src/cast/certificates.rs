//! The certificates that identify Cast devices.
//!
//! They are stored in `chromecast.json` in the app folder, by device id, with
//! the name of each device. A certificate is stored as its fingerprint. It is
//! the permanent certificate of the device, if the device proves that it has
//! the key. Otherwise it is the certificate that the device showed in the
//! first cast.
//!
//! If a device shows another certificate later, another device on the network
//! can be posing as it. Plays does not cast to it until the user trusts it
//! with the command `cast.trust`. Without a folder, as in tests, the
//! certificates stay in memory while the app runs.

use std::collections::BTreeMap;
use std::path::PathBuf;

use ::chromecast::Fingerprint;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use crate::files::{self, Folder, Saver};

const FILE: &str = "chromecast.json";

/// A device's certificate, as it's kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Known {
    /// What it was called, to tell it by in the file.
    name: String,
    /// As `Fingerprint` writes it.
    certificate: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// By device id.
    devices: BTreeMap<String, Known>,
}

/// The certificates of all Cast devices that Plays has cast to.
pub struct Certificates {
    file: Option<PathBuf>,
    kept: Mutex<Kept>,
    saver: Option<Saver>,
}

impl Certificates {
    /// Loads the certificates from `folder`.
    ///
    /// If the file does not exist or cannot be read, there are none. An
    /// unreadable file is kept with the suffix `.bad`.
    pub fn load(folder: &Folder) -> Self {
        let file = folder.file(FILE);
        let kept = file.as_deref().map(files::read_json).unwrap_or_default();
        Self {
            file,
            kept: Mutex::new(kept),
            saver: None,
        }
    }

    /// Saves later changes with `saver`, which writes them soon and not on the
    /// UI thread. Without this, each change is written at once.
    pub fn saved_by(self, saver: Saver) -> Self {
        Self {
            saver: Some(saver),
            ..self
        }
    }

    /// Returns the fingerprint of the certificate of the device with this id.
    ///
    /// Returns `None` if there is none, or if it cannot be read. The device is
    /// then identified by the certificate that it shows next.
    pub fn known(&self, id: &str) -> Option<Fingerprint> {
        let kept = self.kept.lock();
        let certificate = &kept.devices.get(id)?.certificate;
        certificate
            .parse()
            .inspect_err(|err| log::warn!("cast: ignoring {id}'s certificate: {err}"))
            .ok()
    }

    /// Stores the certificate of the device with this id and name.
    pub fn keep(&self, id: &str, name: &str, certificate: Fingerprint) {
        let mut kept = self.kept.lock();
        let known = Known {
            name: name.to_owned(),
            certificate: certificate.to_string(),
        };
        if kept.devices.get(id) != Some(&known) {
            kept.devices.insert(id.to_owned(), known);
            self.save(&kept);
        }
    }

    /// Removes the certificate of the device with this id. Any certificate
    /// that the device shows next is then accepted.
    pub fn forget(&self, id: &str) {
        let mut kept = self.kept.lock();
        if kept.devices.remove(id).is_some() {
            self.save(&kept);
        }
    }

    fn save(&self, kept: &Kept) {
        files::save_json(self.file.as_deref(), kept, self.saver.as_ref());
    }
}

#[cfg(test)]
#[path = "tests/certificates.rs"]
mod tests;
