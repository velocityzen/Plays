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
    /// Each sender paired with, by its pairing id.
    senders: BTreeMap<String, Sender>,
}

/// A sender paired with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Sender {
    /// Its public key, in hex.
    key: String,
    /// What it called itself as it last connected.
    #[serde(skip_serializing_if = "String::is_empty")]
    name: String,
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
    /// afresh where none is kept or what is kept is no key, so senders pair
    /// again. Or why the keychain that keeps it doesn't give it, as while
    /// it's locked: the key and the senders stay kept. The keychain may ask
    /// the user first, so it's asked off the UI thread.
    pub fn identity(&self) -> Result<Identity, String> {
        let saved = self.saved.lock().clone();
        let text = if saved.in_keychain {
            let keys = self.keys.as_ref().ok_or("this build uses no keychain")?;
            keys.get(ACCOUNT).map_err(|err| err.to_string())?
        } else {
            saved.secret
        };
        if let Some(secret) = text.as_deref().and_then(seed) {
            return Ok(peers::identity(secret));
        }
        // A key made at random, under the id its advert gives.
        let identity = peers::identity(Identity::new("").secret());
        self.keep_secret(&identity);
        Ok(identity)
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
            .filter_map(|(id, sender)| {
                Some(Controller {
                    id: id.clone(),
                    key: seed(&sender.key)?,
                })
            })
            .collect()
    }

    /// The senders paired with, by name: each one's id and name, or the
    /// start of its id where it hasn't connected yet.
    pub fn named(&self) -> Vec<(String, String)> {
        let saved = self.saved.lock();
        let mut named: Vec<(String, String)> = saved
            .senders
            .iter()
            .filter(|(_, sender)| seed(&sender.key).is_some())
            .map(|(id, sender)| {
                let name = match sender.name.as_str() {
                    "" => format!("Plays {}", id.get(..8).unwrap_or(id)),
                    name => name.to_owned(),
                };
                (id.clone(), name)
            })
            .collect();
        named.sort_by_cached_key(|(id, name)| (name.to_lowercase(), id.clone()));
        named
    }

    /// Keep `sender`, paired with just now, by the name it said as it
    /// asked, if any, till it connects.
    pub fn keep(&self, sender: &Controller, name: Option<&str>) {
        let mut saved = self.saved.lock();
        let key = hex(&sender.key);
        saved.senders.insert(
            sender.id.clone(),
            Sender {
                key,
                name: name.unwrap_or_default().to_owned(),
            },
        );
        self.save(&saved);
    }

    /// Note that sender `id` connected as `name`.
    pub fn connected(&self, id: &str, name: &str) {
        let mut saved = self.saved.lock();
        let Some(sender) = saved.senders.get_mut(id) else {
            return;
        };
        if sender.name != name {
            sender.name = name.to_owned();
            self.save(&saved);
        }
    }

    /// Forget sender `id`, which pairs again with a PIN: whether it was
    /// paired.
    pub fn forget(&self, id: &str) -> bool {
        let mut saved = self.saved.lock();
        let forgot = saved.senders.remove(id).is_some();
        if forgot {
            self.save(&saved);
        }
        forgot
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

#[cfg(test)]
#[path = "tests/kept_properties.rs"]
mod properties;
