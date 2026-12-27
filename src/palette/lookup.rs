//! The information that the palette needs from the app.
//!
//! The trait [`Lookup`] gives access to the commands, their keys, the files
//! and the settings. The app implements it in `palette_view`. Tests use their
//! own implementation.

use std::path::PathBuf;

use serde_json::Value;

use crate::api::Target;
use crate::cast::Protocol;

/// Read access to the app for the palette.
pub trait Lookup {
    /// Runs the query `command` on `target` and returns its result, or null if
    /// it fails.
    fn query(&mut self, command: &str, target: &Target) -> Value;

    /// Returns the current state of what `command` changes on `target`, or
    /// null if it has no state.
    fn state(&mut self, command: &str, target: &Target) -> Value;

    /// Returns `true` if `command` can run on `target` now.
    fn can_run(&mut self, command: &str, target: &Target) -> bool;

    /// Returns the keys of `command`, in the form of the settings.
    fn keys(&self, command: &str) -> Vec<String>;

    /// Returns the media files in the folder of the focused block of `window`,
    /// and the file that this block plays.
    ///
    /// The list is empty until the app has read the folder. For a stream,
    /// there are no files.
    fn folder_files(&self, window: &Target) -> (Vec<PathBuf>, Option<PathBuf>);

    /// Returns the addresses of the recent files and streams, starting with
    /// the latest.
    fn recent_files(&mut self) -> Vec<String>;

    /// Returns the available cast protocols. Some settings exist once for each
    /// protocol.
    fn protocols(&self) -> Vec<Protocol>;

    /// Returns the current value of the setting `key`.
    fn setting(&self, key: &str) -> Value;

    /// Returns the names of the installed font families, in alphabetical
    /// order.
    fn fonts(&self) -> Vec<String>;
}

#[cfg(test)]
#[path = "tests/lookup.rs"]
pub(super) mod tests;
