//! The Quick Look previews of sounds, which follow the default player on macOS.
//!
//! `Plays.app` has a Quick Look extension for each sound format that macOS
//! previews too. Quick Look asks an extension for every file of its format, so
//! Plays switches it on only while Plays is the default player of the format.
//!
//! The user can switch an extension in System Settings as well. Plays leaves
//! that as it is, until the default player of the format changes.
//!
//! Tests build this module on every system, with a replacement for `pluginkit`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use file_types::{Format, macos};
use parking_lot::Mutex;

use crate::files;

/// The file with the state that Plays gave each extension last.
pub const FILE: &str = "previews.json";

/// The identifier of the extension for each format, without the file extension
/// of the format. `script/bundle-macos` has it too, and the name of its folder.
const ID: &str = "com.2dubs.plays.preview";

/// Whether each extension is on, by the file extension of its format.
type Switched = BTreeMap<String, bool>;

/// The tool `pluginkit`, which macOS has for extensions.
pub struct PluginKit {
    pub program: PathBuf,
    /// The folder of the app with its extensions.
    pub extensions: PathBuf,
}

impl PluginKit {
    /// Switches the extension for `format` on or off.
    ///
    /// # Errors
    ///
    /// Returns the reason if the extension is not as `on` says afterwards.
    pub fn switch(&self, format: &Format, on: bool) -> Result<(), String> {
        let extension = format.extension();
        let path = (self.extensions).join(format!("PlaysPreview-{extension}.appex"));
        if !path.is_dir() {
            return Err("the app does not have it".to_owned());
        }
        let id = format!("{ID}.{extension}");
        // macOS ignores a switch of an extension that it does not know yet, as
        // after an update of Plays.
        self.run(&["-a".as_ref(), path.as_os_str()])?;
        let choice = if on { "use" } else { "ignore" };
        self.run(&["-e", choice, "-i", &id].map(AsRef::as_ref))?;
        let listed = self.run(&["-m", "-i", &id].map(AsRef::as_ref))?;
        let mark = if on { '+' } else { '-' };
        if listed.lines().any(|line| line.starts_with(mark)) {
            Ok(())
        } else {
            Err("macOS did not change it".to_owned())
        }
    }

    /// Runs the tool with `args`, and returns what it writes.
    fn run(&self, args: &[&std::ffi::OsStr]) -> Result<String, String> {
        let output = Command::new(&self.program)
            .args(args)
            .output()
            .map_err(|err| format!("can't run pluginkit: {err}"))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            Err(format!("pluginkit failed: {said}"))
        }
    }
}

/// Switches the extension of each format on if `plays` says that Plays opens its
/// files, and off if not. The file at `path` keeps the states.
///
/// Only a change of the default player switches an extension. One that `switch`
/// cannot switch stays as it is, until the next call.
pub fn follow(
    path: &Path,
    plays: impl Fn(&'static Format) -> bool,
    switch: impl Fn(&Format, bool) -> Result<(), String>,
) {
    /// Settings can ask for it while the start of the app still does.
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock();
    let mut switched: Switched = files::read_json(path);
    let before = switched.clone();
    for (format, _) in macos::followed() {
        let (extension, on) = (format.extension(), plays(format));
        if switched.get(extension) == Some(&on) {
            continue;
        }
        match switch(format, on) {
            Ok(()) => {
                switched.insert(extension.to_owned(), on);
            }
            Err(why) => log::warn!("the previews of .{extension} files don't follow: {why}"),
        }
    }
    if switched != before {
        files::save_json(Some(path), &switched, None);
    }
}

#[cfg(test)]
#[path = "../tests/previews.rs"]
mod tests;
