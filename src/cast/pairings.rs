//! The stored pairings with AirPlay receivers.
//!
//! They are in `airplay.json` in the app folder, which only the owner can
//! read. The file has the id and the name of each receiver, and the id by
//! which receivers know Plays. The credentials of a pairing are in the
//! keychain of the system ([`Keys`]), under the id of the pairing. They are in
//! the file if the keychain does not accept them.
//!
//! The code that a receiver showed is only in memory and is never saved,
//! because a TV that asks for a code again changes it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use airplay::{Credentials, Sender};
use gpui::Global;
use keychain::Keychain;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use super::spawner::Spawner;
use crate::files::{self, Folder, Saver};

const FILE: &str = "airplay.json";

/// What receivers are told the sender is called.
const SENDER: &str = "Plays";

/// The name of the service under which the keychain stores the credentials.
pub const SERVICE: &str = "Plays AirPlay";

/// A store for secrets, apart from the files of the app.
///
/// This is the keychain of the system. Tests use their own store.
pub trait Keys: Send + Sync {
    /// Returns the secret stored under `account`, or `None` if there is none.
    fn get(&self, account: &str) -> Result<Option<String>, keychain::Error>;
    /// Stores `secret` under `account`. The keychain shows `label` to the
    /// user.
    fn set(&self, account: &str, label: &str, secret: &str) -> Result<(), keychain::Error>;
    /// Deletes the secret stored under `account`.
    fn delete(&self, account: &str) -> Result<(), keychain::Error>;
}

impl Keys for Keychain {
    fn get(&self, account: &str) -> Result<Option<String>, keychain::Error> {
        Keychain::get(self, account)
    }

    fn set(&self, account: &str, label: &str, secret: &str) -> Result<(), keychain::Error> {
        Keychain::set(self, account, label, secret)
    }

    fn delete(&self, account: &str) -> Result<(), keychain::Error> {
        Keychain::delete(self, account)
    }
}

/// Returns the keychain of the system, which stores secrets under the name
/// `service`.
///
/// Returns `None` in tests and smoke runs, so that they do not change the
/// keychain of the user. Also returns `None` in debug builds on macOS, where
/// the keychain asks the user for permission after each new build.
pub fn system_keys(service: &str) -> Option<Arc<dyn Keys>> {
    if cfg!(any(
        test,
        feature = "smoke",
        all(target_os = "macos", debug_assertions)
    )) {
        return None;
    }
    Some(Arc::new(Keychain::new(service)))
}

/// A receiver paired with.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Paired {
    name: String,
    /// The account its credentials are kept as in the keychain: the
    /// pairing's own id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    /// As `Credentials::to_text` gives them, where the keychain doesn't
    /// keep them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    credentials: Option<String>,
    /// Whether they're its password, not a pairing: what it asks for,
    /// known without the keychain.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    password: bool,
    /// What it said of itself as they were kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    said: Option<Said>,
}

/// What a receiver reports about itself: its public key, and whether it
/// supports AirPlay 2.
///
/// Any device on the network can report the same, so this proves nothing. It
/// protects a stored password: the password goes only to a receiver that
/// reports the same as when it was stored. Otherwise the user must enter the
/// password again. A pairing with a PIN does not need this, because the
/// receiver proves that it has its key.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Said {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    airplay2: bool,
}

impl Said {
    /// Returns what `receiver` reports now.
    pub fn of(receiver: &airplay::Device) -> Self {
        Self {
            key: receiver
                .public_key
                .map(|key| key.iter().map(|byte| format!("{byte:02x}")).collect()),
            airplay2: receiver.airplay2(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// The id Plays goes by, made up the first time it's asked for.
    sender: Option<String>,
    /// By receiver id.
    receivers: BTreeMap<String, Paired>,
}

/// The pairings with AirPlay receivers.
///
/// The AirPlay target connects with them, and Settings can remove them.
/// Without a folder, as in tests, they stay in memory while the app runs.
pub struct Pairings {
    file: Option<PathBuf>,
    kept: Mutex<Kept>,
    saver: Option<Saver>,
    keys: Option<Arc<dyn Keys>>,
    /// The code each receiver showed when paired with, by receiver id.
    codes: Mutex<BTreeMap<String, String>>,
    /// Where what the keychain kept is deleted.
    spawner: Spawner,
}

/// The AirPlay pairings of the app, for Settings.
#[derive(Clone)]
pub struct AppPairings(pub Arc<Pairings>);

impl Global for AppPairings {}

impl Pairings {
    /// Loads the pairings from `folder`, and uses `keys` for their
    /// credentials.
    ///
    /// If the file does not exist or cannot be read, there are none. An
    /// unreadable file is kept with the suffix `.bad`. Without `keys`, the
    /// credentials are stored in the file.
    pub fn load(folder: &Folder, keys: Option<Arc<dyn Keys>>) -> Self {
        let file = folder.file(FILE);
        let kept = file.as_deref().map(files::read_json).unwrap_or_default();
        Self {
            file,
            kept: Mutex::new(kept),
            saver: None,
            keys,
            codes: Mutex::default(),
            spawner: Spawner::Threads,
        }
    }

    /// Sets where credentials are deleted from the keychain.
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

    /// Returns the name and the id by which receivers know Plays.
    ///
    /// The first call creates the id and saves it. All later calls return the
    /// same id.
    pub fn sender_or_create(&self) -> Sender {
        let mut kept = self.kept.lock();
        if let Some(id) = &kept.sender {
            return Sender {
                name: SENDER.into(),
                id: id.clone(),
                remote: None,
            };
        }
        let sender = Sender::new(SENDER);
        kept.sender = Some(sender.id.clone());
        self.save(&kept);
        sender
    }

    /// Returns the credentials for the receiver with this id.
    ///
    /// They include the code that the receiver showed, if the pairing was made
    /// since the app started. Returns `None` if there is no pairing, or if the
    /// keychain does not provide it. The user must then pair again. The
    /// keychain can ask the user for permission, so do not call this on the UI
    /// thread.
    pub fn credentials(&self, id: &str) -> Option<Credentials> {
        let credentials = self.kept_credentials(id)?;
        Some(match self.codes.lock().get(id) {
            Some(code) => credentials.with_code(code.as_str()),
            None => credentials,
        })
    }

    /// Returns the credentials that are safe to send to `receiver`.
    ///
    /// This is the same as [`credentials`](Self::credentials), except for a
    /// password. A password is returned only if the receiver reports the same
    /// about itself as when the password was stored. Otherwise the result is
    /// `None`, and the user must enter the password again.
    pub fn credentials_for(&self, receiver: &airplay::Device) -> Option<Credentials> {
        {
            let kept = self.kept.lock();
            let paired = kept.receivers.get(&receiver.id)?;
            if paired.password && paired.said.as_ref() != Some(&Said::of(receiver)) {
                log::warn!(
                    "airplay: {} doesn't say what it said as its password was kept; asking for it again",
                    paired.name
                );
                return None;
            }
        }
        self.credentials(&receiver.id)
    }

    fn kept_credentials(&self, id: &str) -> Option<Credentials> {
        // Not held while the keychain's asked.
        let paired = self.kept.lock().receivers.get(id)?.clone();
        if let Some(text) = &paired.credentials {
            return Credentials::from_text(text);
        }
        let key = paired.key?;
        let Some(keys) = &self.keys else {
            log::info!(
                "airplay: {} was paired with in the keychain, not used here",
                paired.name
            );
            return None;
        };
        match keys.get(&key) {
            Ok(text) => text.and_then(|text| Credentials::from_text(&text)),
            Err(err) => {
                log::warn!("airplay: can't read {}'s pairing: {err}", paired.name);
                None
            }
        }
    }

    /// Stores the credentials for the receiver with this id and name, and
    /// replaces earlier ones.
    ///
    /// `said` is what the receiver reports about itself now. The credentials
    /// go into the keychain, or into the file if the keychain does not accept
    /// them. The code that the receiver showed stays in memory only.
    pub fn keep(&self, id: &str, name: &str, said: Said, credentials: &Credentials) {
        match credentials.code() {
            Some(code) => self.codes.lock().insert(id.to_owned(), code.to_owned()),
            None => self.codes.lock().remove(id),
        };
        let text = credentials.to_text();
        let key = credentials.id().to_owned();
        let label = if credentials.is_password() {
            format!("Plays: AirPlay password for {name}")
        } else {
            format!("Plays: AirPlay pairing with {name}")
        };
        let in_keys = self.keys.as_ref().map(|keys| keys.set(&key, &label, &text));
        let paired = match in_keys {
            Some(Ok(())) => Paired {
                name: name.to_owned(),
                key: Some(key.clone()),
                credentials: None,
                password: credentials.is_password(),
                said: Some(said),
            },
            in_keys => {
                if let Some(Err(err)) = in_keys {
                    log::warn!("airplay: keeping {name}'s pairing in {FILE}: {err}");
                }
                Paired {
                    name: name.to_owned(),
                    key: None,
                    credentials: Some(text),
                    password: credentials.is_password(),
                    said: Some(said),
                }
            }
        };
        let replaced = {
            let mut kept = self.kept.lock();
            let replaced = kept.receivers.insert(id.to_owned(), paired);
            self.save(&kept);
            replaced
        };
        if let Some(earlier) = replaced.and_then(|paired| paired.key)
            && earlier != key
        {
            let_go_of(earlier, "airplay", self.keys.as_ref(), self.spawner);
        }
    }

    /// Removes the pairing with the receiver that has this id. A later
    /// connection needs the PIN or the password again.
    pub fn forget(&self, id: &str) {
        self.codes.lock().remove(id);
        let removed = {
            let mut kept = self.kept.lock();
            let removed = kept.receivers.remove(id);
            if removed.is_some() {
                self.save(&kept);
            }
            removed
        };
        if let Some(key) = removed.and_then(|paired| paired.key) {
            let_go_of(key, "airplay", self.keys.as_ref(), self.spawner);
        }
    }

    /// Returns the id and the name of each paired receiver, sorted by name.
    pub fn paired(&self) -> Vec<(String, String)> {
        let kept = self.kept.lock();
        let mut paired: Vec<(String, String)> = kept
            .receivers
            .iter()
            .map(|(id, paired)| (id.clone(), paired.name.clone()))
            .collect();
        paired.sort_by_cached_key(|(id, name)| (name.to_lowercase(), id.clone()));
        paired
    }

    fn save(&self, kept: &Kept) {
        files::save_json(self.file.as_deref(), kept, self.saver.as_ref());
    }
}

/// What's kept in the keychain as `key` deleted, off the UI thread, as the
/// keychain may ask the user first, where `spawner` says; `what` is paired
/// with, for the log. Each pairing's key is its own, so one kept since
/// isn't deleted in its place.
pub(super) fn let_go_of(
    key: String,
    what: &'static str,
    keys: Option<&Arc<dyn Keys>>,
    spawner: Spawner,
) {
    let Some(keys) = keys.cloned() else {
        return;
    };
    let failed = move |err: &dyn std::fmt::Display| {
        log::warn!("{what}: can't delete a pairing from the keychain: {err}");
    };
    let deleting = spawner.spawn(what, "keys", move || {
        if let Err(err) = keys.delete(&key) {
            failed(&err);
        }
    });
    if let Err(err) = deleting {
        failed(&err);
    }
}

#[cfg(test)]
#[path = "tests/pairings.rs"]
pub(crate) mod tests;
