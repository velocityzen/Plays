//! The data that receiving stores between runs.
//!
//! The file `receiving.json` in the folder of the app has the paired senders
//! and their public keys. Only the owner can read it. This Plays has a key of
//! its own, which proves its identity to senders. That key is in the keychain
//! of the system (`Keys`), or in the file if the keychain does not accept it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use pairing::hex::{hex, unhex};
use parking_lot::Mutex;
use peers::{Controller, Identity, Senders};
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

/// The paired senders, and the key of this Plays.
///
/// Without a folder, as in tests, the data exists only while the app runs.
/// With a [`Saver`], changes are saved soon and off the UI thread. Without
/// one, they are saved immediately.
pub struct Kept {
    file: Option<PathBuf>,
    saved: Mutex<Saved>,
    saver: Option<Saver>,
    keys: Option<Arc<dyn Keys>>,
}

impl Kept {
    /// Loads the data from `folder`. `keys` is the keychain, if this build
    /// uses one.
    ///
    /// The data is empty if there is no file, or if the file cannot be read or
    /// is not valid. Plays keeps an unusable file as `receiving.json.bad`.
    pub fn load(folder: &Folder, keys: Option<Arc<dyn Keys>>) -> Self {
        let file = folder.file(FILE);
        let saved = file.as_deref().map(files::read_json).unwrap_or_default();
        Self {
            file,
            saved: Mutex::new(saved),
            saver: None,
            keys,
        }
    }

    /// Returns this value, with changes saved by `saver` from now on.
    pub fn saved_by(self, saver: Saver) -> Self {
        Self {
            saver: Some(saver),
            ..self
        }
    }

    /// Returns the identity of this Plays, and creates and stores a new one if
    /// there is none.
    ///
    /// A new identity also replaces a stored key that is not valid. All
    /// senders must then pair again. The keychain can ask the user for
    /// permission, so do not call this on the UI thread.
    ///
    /// # Errors
    ///
    /// Returns the reason if the key is in the keychain but cannot be read,
    /// for example because the keychain is locked. The key and the senders
    /// stay stored.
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

    /// Returns the paired senders and their public keys, sorted by id.
    #[cfg(test)]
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

    /// Returns the id and the name of each paired sender, sorted by name.
    ///
    /// If the name of a sender is not known yet, it is made from the start of
    /// its id.
    pub fn senders_by_name(&self) -> Vec<(String, String)> {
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

    /// Stores `name` as the name of the sender `id`, which just connected. An
    /// unknown sender is ignored.
    pub fn set_sender_name(&self, id: &str, name: &str) {
        let mut saved = self.saved.lock();
        let Some(sender) = saved.senders.get_mut(id) else {
            return;
        };
        if sender.name != name {
            sender.name = name.to_owned();
            self.save(&saved);
        }
    }

    fn save(&self, saved: &Saved) {
        files::save_json(self.file.as_deref(), saved, self.saver.as_ref());
    }
}

impl Senders for Kept {
    fn key(&self, id: &str) -> Option<[u8; 32]> {
        let saved = self.saved.lock();
        seed(&saved.senders.get(id)?.key)
    }

    fn keep(&self, sender: &Controller, name: Option<&str>) {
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

    /// It must then pair again with a PIN.
    fn forget(&self, id: &str) -> bool {
        let mut saved = self.saved.lock();
        let forgot = saved.senders.remove(id).is_some();
        if forgot {
            self.save(&saved);
        }
        forgot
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
