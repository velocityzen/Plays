//! The Roon Servers Plays is enabled in, kept in the app's folder
//! (`roon.json`, its owner's alone): each by its id, with its name for
//! Settings. The token each gave, which lets Plays in again, is kept in
//! the system's keychain (`Keys`), under an account of its own; or in the
//! file, where the keychain doesn't take it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use super::pairings::{Keys, let_go_of};
use super::spawner::Spawner;
use crate::files::{self, Folder, Saver};

const FILE: &str = "roon.json";

/// The keychain's service tokens are kept as.
pub const SERVICE: &str = "Plays Roon";

/// A server Plays is enabled in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Server {
    name: String,
    /// The account its token is kept as in the keychain.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    /// Its token, where the keychain doesn't keep it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    token: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    /// By the server's id.
    servers: BTreeMap<String, Server>,
}

/// The servers, shared by the Roon target, which connects to them, and
/// Settings, which can forget them. Without a folder, as in tests, they're
/// kept while the app runs. Saved at once, or soon, off the UI thread, with
/// the app's `Saver`.
pub struct RoonServers {
    file: Option<PathBuf>,
    kept: Mutex<Kept>,
    saver: Option<Saver>,
    keys: Option<Arc<dyn Keys>>,
    /// Where what the keychain kept is deleted.
    spawner: Spawner,
}

/// The app's Roon Servers, for Settings.
#[derive(Clone)]
pub struct AppRoonServers(pub Arc<RoonServers>);

impl gpui::Global for AppRoonServers {}

impl RoonServers {
    /// Those kept in `folder`, their tokens in `keys`, where there are any:
    /// none if there's no file, or it can't be read, in which case it's
    /// saved over once there's one to keep.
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

    /// Whether Plays was enabled in the server `id`, and it isn't forgotten.
    pub fn knows(&self, id: &str) -> bool {
        self.kept.lock().servers.contains_key(id)
    }

    /// The token the server `id` gave, where it can be read: none where the
    /// keychain no longer has it, or won't say, so Plays is enabled there
    /// again. The keychain may ask the user first, so it's asked off the UI
    /// thread.
    pub fn token(&self, id: &str) -> Option<String> {
        // Not held while the keychain's asked.
        let server = self.kept.lock().servers.get(id)?.clone();
        if server.token.is_some() {
            return server.token;
        }
        let (key, keys) = (server.key?, self.keys.as_ref()?);
        keys.get(&key).unwrap_or_else(|err| {
            log::warn!("roon: can't read {}'s token: {err}", server.name);
            None
        })
    }

    /// Keep the `token` that the server `id`, called `name`, gave: in the
    /// keychain, or where it doesn't take it, the file. An earlier one is
    /// let go of.
    pub fn keep(&self, id: &str, name: &str, token: &str) {
        let key = pairing::hex::uuid();
        let label = format!("Plays: enabled in Roon on {name}");
        let in_keys = self.keys.as_ref().map(|keys| keys.set(&key, &label, token));
        if let Some(Err(err)) = &in_keys {
            log::warn!("roon: keeping {name}'s token in {FILE}: {err}");
        }
        let in_keys = matches!(in_keys, Some(Ok(())));
        let server = Server {
            name: name.to_owned(),
            key: in_keys.then_some(key),
            token: (!in_keys).then(|| token.to_owned()),
        };
        let replaced = {
            let mut kept = self.kept.lock();
            let replaced = kept.servers.insert(id.to_owned(), server);
            self.save(&kept);
            replaced
        };
        self.let_go(replaced);
    }

    /// Forget the server `id`, in which Plays is then enabled again to play
    /// there.
    pub fn forget(&self, id: &str) {
        let removed = {
            let mut kept = self.kept.lock();
            let removed = kept.servers.remove(id);
            if removed.is_some() {
                self.save(&kept);
            }
            removed
        };
        self.let_go(removed);
    }

    /// Delete what the keychain kept of `server`.
    fn let_go(&self, server: Option<Server>) {
        if let Some(key) = server.and_then(|server| server.key) {
            let_go_of(key, "roon", self.keys.as_ref(), self.spawner);
        }
    }

    /// The servers, by name: id and name.
    pub fn servers(&self) -> Vec<(String, String)> {
        let kept = self.kept.lock();
        let mut servers: Vec<(String, String)> = (kept.servers.iter())
            .map(|(id, server)| (id.clone(), server.name.clone()))
            .collect();
        servers.sort_by_cached_key(|(id, name)| (name.to_lowercase(), id.clone()));
        servers
    }

    fn save(&self, kept: &Kept) {
        files::save_json(self.file.as_deref(), kept, self.saver.as_ref());
    }
}

#[cfg(test)]
#[path = "tests/roon_servers.rs"]
mod tests;
