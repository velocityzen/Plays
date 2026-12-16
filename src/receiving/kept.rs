//! What receiving keeps, in the app's folder (`receiving.json`, its
//! owner's alone): the senders paired with, by id, with the public keys
//! they prove themselves by; and this Plays' own key, which proves it to
//! them, in the system's keychain (`Keys`), or in the file where the
//! keychain doesn't take it.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use pairing::hex::{hex, unhex};
use parking_lot::Mutex;
use peers::{Controller, Identity};
use serde::{Deserialize, Serialize};

use crate::cast::pairings::Keys;
use crate::files::{self, Folder, Saver};

const FILE: &str = "receiving.json";

/// The account this Plays' key is kept as in the keychain.
const ACCOUNT: &str = "receiver";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    /// The seed of this Plays' key, in hex, where the keychain doesn't
    /// keep it.
    #[serde(skip_serializing_if = "Option::is_none")]
    secret: Option<String>,
    /// Whether the keychain keeps it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    in_keychain: bool,
    /// Each sender's public key, in hex, by its pairing id.
    senders: BTreeMap<String, String>,
}

/// What receiving keeps. Without a folder, as in tests, it's kept while
/// the app runs. Saved at once, or soon, off the UI thread, with the app's
/// `Saver`.
pub struct Kept {
    file: Option<PathBuf>,
    saved: Mutex<Saved>,
    saver: Option<Saver>,
    keys: Option<Arc<dyn Keys>>,
}

impl Kept {
    /// What's kept in `folder`, this Plays' key in `keys` if it's there:
    /// nothing if there's no file, or it can't be read.
    pub fn load(folder: &Folder, keys: Option<Arc<dyn Keys>>) -> Self {
        let file = folder.file(FILE);
        let saved = file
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
            saved: Mutex::new(saved),
            saver: None,
            keys,
        }
    }

    /// This, saved soon, off the UI thread, by `saver`.
    pub fn saved_by(self, saver: Saver) -> Self {
        Self {
            saver: Some(saver),
            ..self
        }
    }

    /// This Plays' identity, as it was kept, or made now and kept: made
    /// afresh where what was kept can't be read, so senders pair again.
    /// The keychain may ask the user first, so it's asked off the UI
    /// thread.
    pub fn identity(&self) -> Identity {
        let saved = self.saved.lock().clone();
        let text = if saved.in_keychain {
            self.keys.as_ref().and_then(|keys| {
                keys.get(ACCOUNT)
                    .inspect_err(|err| log::warn!("receiving: can't read its key: {err}"))
                    .ok()?
            })
        } else {
            saved.secret
        };
        if let Some(secret) = text.as_deref().and_then(seed) {
            return peers::identity(secret);
        }
        // A key made at random, under the id its advert gives.
        let identity = peers::identity(Identity::new("").secret());
        self.keep_secret(&identity);
        identity
    }

    /// Keep `identity`'s key: in the keychain, or where it doesn't take
    /// it, the file. The senders paired with another key are let go of.
    fn keep_secret(&self, identity: &Identity) {
        let text = hex(&identity.secret());
        let label = "Plays: receiving casts";
        let in_keys = self
            .keys
            .as_ref()
            .map(|keys| keys.set(ACCOUNT, label, &text));
        let mut saved = self.saved.lock();
        saved.senders.clear();
        match in_keys {
            Some(Ok(())) => {
                saved.in_keychain = true;
                saved.secret = None;
            }
            in_keys => {
                if let Some(Err(err)) = in_keys {
                    log::warn!("receiving: keeping its key in {FILE}: {err}");
                }
                saved.in_keychain = false;
                saved.secret = Some(text);
            }
        }
        self.save(&saved);
    }

    /// The senders paired with, by id.
    pub fn senders(&self) -> Vec<Controller> {
        let saved = self.saved.lock();
        saved
            .senders
            .iter()
            .filter_map(|(id, key)| {
                Some(Controller {
                    id: id.clone(),
                    key: seed(key)?,
                })
            })
            .collect()
    }

    /// Keep `sender`, paired with just now.
    pub fn keep(&self, sender: &Controller) {
        let mut saved = self.saved.lock();
        saved.senders.insert(sender.id.clone(), hex(&sender.key));
        self.save(&saved);
    }

    fn save(&self, saved: &Saved) {
        let Some(path) = &self.file else {
            return;
        };
        let result = serde_json::to_string_pretty(saved)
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

/// 32 bytes, from their hex.
fn seed(text: &str) -> Option<[u8; 32]> {
    unhex(text)?.try_into().ok()
}

#[cfg(test)]
#[path = "tests/kept.rs"]
mod tests;
