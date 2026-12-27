//! The Roon Servers in which the user enabled Plays.
//!
//! They are stored in `roon.json` in the app folder, which only the owner can
//! read. The file has the id and the name of each server. A server gives Plays
//! a token, which gives access to it again later. The token is in the keychain
//! of the system ([`Keys`]), or in the file if the keychain does not accept
//! it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use super::pairings::{Keys, let_go_of};
use super::spawner::Spawner;
use crate::files::{self, Folder, Saver};

const FILE: &str = "roon.json";

/// The name of the service under which the keychain stores the tokens.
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

/// The Roon Servers in which Plays is enabled, with their tokens.
///
/// The Roon target connects with them, and Settings can remove them. Without a
/// folder, as in tests, they stay in memory while the app runs.
pub struct RoonServers {
    file: Option<PathBuf>,
    kept: Mutex<Kept>,
    saver: Option<Saver>,
    keys: Option<Arc<dyn Keys>>,
    /// Where what the keychain kept is deleted.
    spawner: Spawner,
}

/// The Roon Servers of the app, for Settings.
#[derive(Clone)]
pub struct AppRoonServers(pub Arc<RoonServers>);

impl gpui::Global for AppRoonServers {}

impl RoonServers {
    /// Loads the servers from `folder`, and uses `keys` for their tokens.
    ///
    /// If the file does not exist or cannot be read, there are none. An
    /// unreadable file is kept with the suffix `.bad`. Without `keys`, the
    /// tokens are stored in the file.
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

    /// Sets where tokens are deleted from the keychain.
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

    /// Returns `true` if Plays is enabled in the server with this id.
    pub fn knows(&self, id: &str) -> bool {
        self.kept.lock().servers.contains_key(id)
    }

    /// Returns the token of the server with this id.
    ///
    /// Returns `None` if there is none, or if the keychain does not provide
    /// it. The user must then enable Plays in Roon again. The keychain can ask
    /// the user for permission, so do not call this on the UI thread.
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

    /// Stores the token of the server with this id and name, and replaces an
    /// earlier one.
    ///
    /// The token goes into the keychain, or into the file if the keychain does
    /// not accept it.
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

    /// Removes the server with this id. To play there again, the user must
    /// enable Plays in Roon again.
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

    /// Returns the id and the name of each server, sorted by name.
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
