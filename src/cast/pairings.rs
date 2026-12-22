//! What pairing with AirPlay receivers left, kept in the app's folder
//! (`airplay.json`, its owner's alone): each receiver, by its id, with its
//! name for Settings; and the id Plays goes by, which receivers know it
//! again by. Each receiver's credentials, the key Plays proves itself with
//! among them, are kept in the system's keychain (`Keys`), as the
//! pairing's own id; or in the file, where the keychain doesn't take them.
//! The code each receiver showed is kept while the app runs, never saved,
//! as a TV that asks for it again changes it.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use airplay::{Credentials, Sender};
use gpui::Global;
use keychain::Keychain;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use super::spawner::Spawner;
use super::target::Asks;
use crate::files::{self, Folder, Saver};

const FILE: &str = "airplay.json";

/// What receivers are told the sender is called.
const SENDER: &str = "Plays";

/// The keychain's service credentials are kept as.
pub const SERVICE: &str = "Plays AirPlay";

/// Where credentials are kept, apart from the file: the system's keychain
/// (`keychain`), or in tests one of their own.
pub trait Keys: Send + Sync {
    /// What's kept as `account`, if anything is.
    fn get(&self, account: &str) -> Result<Option<String>, keychain::Error>;
    /// Keep `secret` as `account`, called `label`.
    fn set(&self, account: &str, label: &str, secret: &str) -> Result<(), keychain::Error>;
    /// No longer keep what's kept as `account`.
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

/// The system's keychain, what's kept there kept as `service`. None in
/// tests and smoke runs, which never touch the user's; nor in a debug
/// build on macOS, whose keychain asks whether each new build may read
/// what an earlier one kept.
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

/// What a receiver says of itself, as anyone on the network could: the key
/// it says it has (`pk`), and whether it speaks AirPlay 2. A password goes
/// only to one that says what it said as the password was kept, so another
/// that takes its id, or says it's AirPlay 1, which asks for the password
/// by HTTP Digest, where it was AirPlay 2, is asked for it again instead.
/// A pairing goes by the key the receiver proved it has, so not by this.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Said {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    airplay2: bool,
}

impl Said {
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

/// The pairings, shared by the AirPlay target, which connects with them,
/// and Settings, which can forget them. Without a folder, as in tests,
/// they're kept while the app runs. Saved at once, or soon, off the UI
/// thread, with the app's `Saver`.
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

/// The app's pairings, for Settings.
#[derive(Clone)]
pub struct AppPairings(pub Arc<Pairings>);

impl Global for AppPairings {}

impl Pairings {
    /// Those kept in `folder`, their credentials in `keys`, where there
    /// are any: none if there's no file, or it can't be read, in which case
    /// it's saved over once there's a pairing to keep.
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
            codes: Mutex::default(),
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

    /// Plays, as receivers know it: the same id each time.
    pub fn sender(&self) -> Sender {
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

    /// What pairing with the receiver `id` left, if it was paired with and
    /// it can be read: none where the keychain no longer has it, or won't
    /// say, so it's paired with again. With the code it showed, if it was
    /// paired with while the app runs. The keychain may ask the user
    /// first, so it's asked off the UI thread, as connecting is.
    pub fn credentials(&self, id: &str) -> Option<Credentials> {
        let credentials = self.kept_credentials(id)?;
        Some(match self.codes.lock().get(id) {
            Some(code) => credentials.with_code(code.as_str()),
            None => credentials,
        })
    }

    /// What's kept for `receiver`, as `credentials` gives it, where it may
    /// be given it: its password only where it says of itself what it said
    /// as that was kept; none, so it's asked for again, where it doesn't.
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

    /// Keep what pairing with the receiver `id`, called `name`, which said
    /// of itself `said`, left: in the keychain, or where it doesn't take
    /// it, the file; and the code it showed, while the app runs. What an
    /// earlier pairing with it left is let go of.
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
            self.let_go_of(earlier);
        }
    }

    /// Forget the receiver `id`, which then asks for its PIN, or its
    /// password, again.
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
            self.let_go_of(key);
        }
    }

    /// What's kept in the keychain as `key` deleted, off the UI thread, as
    /// the keychain may ask the user first, where the spawner says. Each
    /// pairing's key is its own, so one kept since isn't deleted in its
    /// place.
    fn let_go_of(&self, key: String) {
        let Some(keys) = self.keys.clone() else {
            return;
        };
        let deleting = self.spawner.spawn("airplay", "keys", move || {
            if let Err(err) = keys.delete(&key) {
                log::warn!("airplay: can't delete a pairing from the keychain: {err}");
            }
        });
        if let Err(err) = deleting {
            log::warn!("airplay: can't delete a pairing from the keychain: {err}");
        }
    }

    /// The receivers paired with, by name: id and name.
    /// What the receiver `id` asks for again once forgotten: its password,
    /// if that's what's kept for it, or the PIN it shows.
    pub fn asks(&self, id: &str) -> Asks {
        match self.kept.lock().receivers.get(id) {
            Some(paired) if paired.password => Asks::Password,
            _ => Asks::Pin,
        }
    }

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
#[path = "tests/pairings.rs"]
pub(crate) mod tests;
