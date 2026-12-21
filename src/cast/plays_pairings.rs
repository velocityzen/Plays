//! What pairing with other Plays left, kept in the app's folder
//! (`plays.json`, its owner's alone): each Plays paired with, by its id,
//! with its name for Settings. What proves this computer to each, and
//! tells each from another, is kept in the system's keychain (`Keys`), as
//! the pairing's own id; or in the file, where the keychain doesn't take
//! it.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use pairing::Paired;
use pairing::hex::{hex, unhex};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use super::pairings::Keys;
use super::spawner::Spawner;
use crate::files::{self, Folder, Saver};

const FILE: &str = "plays.json";

/// The keychain's service pairings with other Plays are kept as.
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

/// The pairings, shared by the Plays target, which connects with them, and
/// Settings, which can forget them. Without a folder, as in tests, they're
/// kept while the app runs. Saved at once, or soon, off the UI thread, with
/// the app's `Saver`.
pub struct PlaysPairings {
    file: Option<PathBuf>,
    kept: Mutex<Kept>,
    saver: Option<Saver>,
    keys: Option<Arc<dyn Keys>>,
    /// Where what the keychain kept is deleted.
    spawner: Spawner,
}

/// The app's pairings with other Plays, for Settings.
#[derive(Clone)]
pub struct AppPlaysPairings(pub Arc<PlaysPairings>);

impl gpui::Global for AppPlaysPairings {}

impl PlaysPairings {
    /// Those kept in `folder`, what proves this computer kept in `keys`,
    /// where there are any: none if there's no file, or it can't be read,
    /// in which case it's saved over once there's a pairing to keep.
    pub fn load(folder: &Folder, keys: Option<Arc<dyn Keys>>) -> Self {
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
            keys,
            spawner: Spawner::Threads,
        }
    }

    /// These, what the keychain kept deleted where `spawner` says.
    #[cfg(test)]
    pub fn deleting_by(self, spawner: Spawner) -> Self {
        Self { spawner, ..self }
    }

    /// These, saved soon, off the UI thread, by `saver`.
    pub fn saved_by(self, saver: Saver) -> Self {
        Self {
            saver: Some(saver),
            ..self
        }
    }

    /// What pairing with the Plays `id` left, if it was paired with and it
    /// can be read: none where the keychain no longer has it, or won't say,
    /// so it's paired with again. The keychain may ask the user first, so
    /// it's asked off the UI thread, as connecting is.
    pub fn paired(&self, id: &str) -> Option<Paired> {
        // Not held while the keychain's asked.
        let receiver = self.kept.lock().receivers.get(id)?.clone();
        read(&receiver, self.keys.as_ref())
    }

    /// Keep what pairing with the Plays `id`, called `name`, left: in the
    /// keychain, or where it doesn't take it, the file. What an earlier
    /// pairing with it left is let go of.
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
            self.let_go_of(earlier);
        }
    }

    /// Forget the Plays `id`, which then asks for a PIN again.
    pub fn forget(&self, id: &str) {
        if let Some(key) = self.take(id).and_then(|receiver| receiver.key) {
            self.let_go_of(key);
        }
    }

    /// Forget the Plays `id`, as `forget` does, and give `tell` what
    /// pairing with it left, to ask it to forget this one too: where the
    /// spawner says, off the UI thread, as the keychain may ask the user
    /// first. What the keychain kept is deleted once `tell` is done.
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

    /// The Plays paired with, by name: id and name.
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

    /// What's kept in the keychain as `key` deleted, off the UI thread, as
    /// the keychain may ask the user first, where the spawner says.
    fn let_go_of(&self, key: String) {
        let Some(keys) = self.keys.clone() else {
            return;
        };
        let deleting = self.spawner.spawn("plays", "keys", move || {
            if let Err(err) = keys.delete(&key) {
                log::warn!("plays: can't delete a pairing from the keychain: {err}");
            }
        });
        if let Err(err) = deleting {
            log::warn!("plays: can't delete a pairing from the keychain: {err}");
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
