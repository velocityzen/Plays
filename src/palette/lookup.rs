//! What the palette reads of the app to list commands and places and to
//! ask for arguments: the API's queries and states, the keys, the files
//! and the settings. The app reads them so (`palette_view`); tests can
//! hand it what they like.

use std::path::PathBuf;

use serde_json::Value;

use crate::api::Target;
use crate::cast::Protocol;

pub trait Lookup {
    /// What the query `command` hands back about `target`, run from the
    /// palette; null if it can't.
    fn query(&mut self, command: &str, target: &Target) -> Value;

    /// What `command` changes, as it is now on `target`; null for
    /// nothing.
    fn state(&mut self, command: &str, target: &Target) -> Value;

    /// Whether `command` can run on `target` now.
    fn can_run(&mut self, command: &str, target: &Target) -> bool;

    /// `command`'s keys, as saved.
    fn keys(&self, command: &str) -> Vec<String>;

    /// The media files in the folder of the front block of the window
    /// `window` names, and the one it plays; none until it has been
    /// looked through, or for a stream.
    fn folder_files(&self, window: &Target) -> (Vec<PathBuf>, Option<PathBuf>);

    /// The files played lately, the latest first.
    fn recent_files(&mut self) -> Vec<String>;

    /// The protocols there are to cast with, which some settings are
    /// kept for.
    fn protocols(&self) -> Vec<Protocol>;

    /// The setting `key`, as it is now.
    fn setting(&self, key: &str) -> Value;

    /// The font families installed, sorted.
    fn fonts(&self) -> Vec<String>;
}

#[cfg(test)]
#[path = "tests/lookup.rs"]
pub(super) mod tests;
