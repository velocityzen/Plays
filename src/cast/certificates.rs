//! The certificate each Cast device showed the first time Plays cast to
//! it, kept in the app's folder (`chromecast.json`) by the device's id,
//! with its name. A device that shows another later is not cast to till
//! the user trusts it (`cast.trust`), as something on the network may pose
//! as it to get what's cast. Without a folder, as in tests, they're kept
//! while the app runs.

use std::collections::BTreeMap;
use std::fs;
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

pub struct Certificates {
    file: Option<PathBuf>,
    kept: Mutex<Kept>,
    saver: Option<Saver>,
}

impl Certificates {
    /// Those kept in `folder`: none if there's no file, or it can't be
    /// read, in which case it's saved over once there's one to keep.
    pub fn load(folder: &Folder) -> Self {
        let file = folder.file(FILE);
        let kept = file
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
            kept: Mutex::new(kept),
            saver: None,
        }
    }

    /// These, saved soon, off the UI thread, by `saver`.
    pub fn saved_by(self, saver: Saver) -> Self {
        Self {
            saver: Some(saver),
            ..self
        }
    }

    /// The certificate device `id` showed the first time, if it's known.
    /// One that can't be read is taken for none, so the device is known
    /// again by the one it shows next.
    pub fn known(&self, id: &str) -> Option<Fingerprint> {
        let kept = self.kept.lock();
        let certificate = &kept.devices.get(id)?.certificate;
        certificate
            .parse()
            .inspect_err(|err| log::warn!("cast: ignoring {id}'s certificate: {err}"))
            .ok()
    }

    /// Know device `id`, called `name`, by `certificate` from now on.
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

    /// Know device `id` no longer, so whatever it shows next is taken.
    pub fn forget(&self, id: &str) {
        let mut kept = self.kept.lock();
        if kept.devices.remove(id).is_some() {
            self.save(&kept);
        }
    }

    fn save(&self, kept: &Kept) {
        let Some(path) = &self.file else {
            return;
        };
        let result = serde_json::to_string_pretty(kept)
            .map_err(std::io::Error::from)
            .and_then(|json| match &self.saver {
                Some(saver) => {
                    saver.write_soon(path.clone(), json.into_bytes());
                    Ok(())
                }
                None => files::write_whole(path, json.as_bytes()),
            });
        if let Err(err) = result {
            log::warn!("could not save {}: {err}", path.display());
        }
    }
}

#[cfg(test)]
#[path = "tests/certificates.rs"]
mod tests;
