//! The stored pairings with other copies of Plays.
//!
//! They are in `plays.json` in the app folder, which only the owner can read.
//! The file has the id and the name of each paired Plays. The secrets of a
//! pairing are in the keychain of the system ([`Keys`]), under the id of the
//! pairing. They are in the file if the keychain does not accept them.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use pairing::Paired;
use pairing::hex::{hex, unhex};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use super::pairings::{Keys, let_go_of};
use super::spawner::Spawner;
use crate::files::{self, Folder, Saver};

const FILE: &str = "plays.json";

/// The name of the service under which the keychain stores the pairings.
pub const SERVICE: &str = "Plays on Plays";

/// A Plays paired with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Receiver {
    name: String,
    /// The account its pairing is kept as in the keychain: the pairing's
    /// own id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    /// As `to_text` writes it, where the keychain doesn't keep it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    paired: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// By the receiver's id.
    receivers: BTreeMap<String, Receiver>,
}

/// The pairings with other copies of Plays.
///
/// The Plays target connects with them, and Settings can remove them. Without
/// a folder, as in tests, they stay in memory while the app runs.
pub struct PlaysPairings {
    file: Option<PathBuf>,
    kept: Mutex<Kept>,
    saver: Option<Saver>,
    keys: Option<Arc<dyn Keys>>,
    /// Where what the keychain kept is deleted.
    spawner: Spawner,
}

/// The pairings of the app with other copies of Plays, for Settings.
#[derive(Clone)]
pub struct AppPlaysPairings(pub Arc<PlaysPairings>);

impl gpui::Global for AppPlaysPairings {}

impl PlaysPairings {
    /// Loads the pairings from `folder`, and uses `keys` for their secrets.
    ///
    /// If the file does not exist or cannot be read, there are none. An
    /// unreadable file is kept with the suffix `.bad`. Without `keys`, the
    /// secrets are stored in the file.
    pub fn load(folder: &Folder, keys: Option<Arc<dyn Keys>>) -> Self {
        let file = folder.file(FILE);
        let kept = file.as_deref().map(files::read_json).unwrap_or_default();
        Self {
            file,
            kept: Mutex::new(kept),
            saver: None,
            keys,
            spawner: Spawner::Threads,
        }
    }

    /// Sets where secrets are deleted from the keychain.
    #[cfg(test)]
    pub fn deleting_by(self, spawner: Spawner) -> Self {
        Self { spawner, ..self }
    }

    /// Saves later changes with `saver`, which writes them soon and not on the
    /// UI thread. Without this, each change is written at once.
    pub fn saved_by(self, saver: Saver) -> Self {
        Self {
            saver: Some(saver),
            ..self
        }
    }

    /// Returns the pairing with the Plays that has this id.
    ///
    /// Returns `None` if there is none, or if the keychain does not provide
    /// it. The user must then pair again. The keychain can ask the user for
    /// permission, so do not call this on the UI thread.
    pub fn paired(&self, id: &str) -> Option<Paired> {
        // Not held while the keychain's asked.
        let receiver = self.kept.lock().receivers.get(id)?.clone();
        read(&receiver, self.keys.as_ref())
    }

    /// Stores the pairing with the Plays that has this id and name, and
    /// replaces an earlier one.
    ///
    /// The secrets go into the keychain, or into the file if the keychain does
    /// not accept them.
    pub fn keep(&self, id: &str, name: &str, paired: &Paired) {
        let text = to_text(paired);
        let key = paired.id.clone();
        let label = format!("Plays: pairing with {name}");
        let in_keys = self.keys.as_ref().map(|keys| keys.set(&key, &label, &text));
        let receiver = match in_keys {
            Some(Ok(())) => Receiver {
                name: name.to_owned(),
                key: Some(key.clone()),
                paired: None,
            },
            in_keys => {
                if let Some(Err(err)) = in_keys {
                    log::warn!("plays: keeping {name}'s pairing in {FILE}: {err}");
                }
                Receiver {
                    name: name.to_owned(),
                    key: None,
                    paired: Some(text),
                }
            }
        };
        let replaced = {
            let mut kept = self.kept.lock();
            let replaced = kept.receivers.insert(id.to_owned(), receiver);
            self.save(&kept);
            replaced
        };
        if let Some(earlier) = replaced.and_then(|receiver| receiver.key)
            && earlier != key
        {
            let_go_of(earlier, "plays", self.keys.as_ref(), self.spawner);
        }
    }

    /// Removes the pairing with the Plays that has this id. A later cast needs
    /// the PIN again.
    pub fn forget(&self, id: &str) {
        if let Some(key) = self.take(id).and_then(|receiver| receiver.key) {
            let_go_of(key, "plays", self.keys.as_ref(), self.spawner);
        }
    }

    /// Removes a pairing in the same way as [`forget`](Self::forget), and
    /// passes it to `tell`.
    ///
    /// `tell` can then ask the other Plays to remove its side of the pairing.
    /// It does not run on the UI thread, because the keychain can ask the user
    /// for permission first. The secrets are deleted from the keychain after
    /// `tell` returns. `tell` does not run if there is no pairing, or if the
    /// keychain does not provide it.
    pub fn forget_telling(&self, id: &str, tell: impl FnOnce(Paired) + Send + 'static) {
        let Some(receiver) = self.take(id) else {
            return;
        };
        let keys = self.keys.clone();
        let name = receiver.name.clone();
        let telling = self.spawner.spawn("forget", &name, move || {
            if let Some(paired) = read(&receiver, keys.as_ref()) {
                tell(paired);
            }
            if let (Some(key), Some(keys)) = (&receiver.key, &keys)
                && let Err(err) = keys.delete(key)
            {
                log::warn!("plays: can't delete a pairing from the keychain: {err}");
            }
        });
        if let Err(err) = telling {
            log::warn!("plays: can't ask {name} to forget this Plays: {err}");
        }
    }

    /// What's kept of the Plays `id`, taken out of what's kept.
    fn take(&self, id: &str) -> Option<Receiver> {
        let mut kept = self.kept.lock();
        let removed = kept.receivers.remove(id);
        if removed.is_some() {
            self.save(&kept);
        }
        removed
    }

    /// Returns the id and the name of each paired Plays, sorted by name.
    pub fn receivers(&self) -> Vec<(String, String)> {
        let kept = self.kept.lock();
        let mut receivers: Vec<(String, String)> = kept
            .receivers
            .iter()
            .map(|(id, receiver)| (id.clone(), receiver.name.clone()))
            .collect();
        receivers.sort_by_cached_key(|(id, name)| (name.to_lowercase(), id.clone()));
        receivers
    }

    fn save(&self, kept: &Kept) {
        files::save_json(self.file.as_deref(), kept, self.saver.as_ref());
    }
}

/// What pairing with `receiver` left, as the file or the keychain (`keys`)
/// keeps it: none where neither can say.
fn read(receiver: &Receiver, keys: Option<&Arc<dyn Keys>>) -> Option<Paired> {
    if let Some(text) = &receiver.paired {
        return from_text(text);
    }
    let key = receiver.key.as_ref()?;
    let Some(keys) = keys else {
        log::info!(
            "plays: {} was paired with in the keychain, not used here",
            receiver.name
        );
        return None;
    };
    match keys.get(key) {
        Ok(text) => text.and_then(|text| from_text(&text)),
        Err(err) => {
            log::warn!("plays: can't read {}'s pairing: {err}", receiver.name);
            None
        }
    }
}

/// A pairing as text, to keep: its id, its secret, and the receiver's id
/// and key, the secret and key in hex.
#[derive(Serialize, Deserialize)]
struct AsText {
    id: String,
    secret: String,
    receiver: String,
    receiver_key: String,
}

fn to_text(paired: &Paired) -> String {
    let text = AsText {
        id: paired.id.clone(),
        secret: hex(&paired.secret),
        receiver: paired.accessory.clone(),
        receiver_key: hex(&paired.accessory_key),
    };
    serde_json::to_string(&text).unwrap_or_default()
}

/// The pairing `text` keeps; none where it isn't one.
fn from_text(text: &str) -> Option<Paired> {
    let text: AsText = serde_json::from_str(text).ok()?;
    Some(Paired {
        id: text.id,
        secret: unhex(&text.secret)?.try_into().ok()?,
        accessory: text.receiver,
        accessory_key: unhex(&text.receiver_key)?.try_into().ok()?,
    })
}

#[cfg(test)]
#[path = "tests/plays_pairings.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/plays_pairings_properties.rs"]
mod properties;
