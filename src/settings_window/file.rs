//! The menu for the settings file, without its dialogs: its items, the default
//! folder for a copy, and the code that writes and reads a copy.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::files;
use crate::settings::Settings;

/// The default name of a copy.
pub const EXPORT_NAME: &str = "Plays Settings.json";

/// An item of the menu. The variants are in the order of the menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// Shows the file in its folder.
    Show,
    Export,
    Import,
    /// Returns all settings to their defaults, after the user confirms it.
    Reset,
}

impl Item {
    /// Returns the title of the item.
    pub fn label(self) -> &'static str {
        match self {
            Self::Show => "Open Folder",
            Self::Export => "Export…",
            Self::Import => "Import…",
            Self::Reset => "Reset to Defaults…",
        }
    }

    /// Returns the id of the row.
    pub fn id(self) -> &'static str {
        match self {
            Self::Show => "settings-file-show",
            Self::Export => "settings-file-export",
            Self::Import => "settings-file-import",
            Self::Reset => "settings-file-reset",
        }
    }

    /// Returns `true` if there is a line above the item.
    pub fn apart(self) -> bool {
        self == Self::Reset
    }
}

/// Returns the items of the menu. [`Item::Show`] is there only if `has_file`
/// is `true`.
pub fn items(has_file: bool) -> Vec<Item> {
    let show = has_file.then_some(Item::Show);
    show.into_iter()
        .chain([Item::Export, Item::Import, Item::Reset])
        .collect()
}

/// Returns the folder that the dialog for a copy opens first. This is the
/// Documents folder, or the home folder.
pub fn export_folder() -> PathBuf {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_default()
}

/// Writes the settings in `json` to a copy at `path`.
pub fn write_copy(path: &Path, json: &str) -> io::Result<()> {
    files::write_theirs(path, json.as_bytes())
}

/// Reads the settings from the copy at `path`.
pub fn read_copy(path: &Path) -> anyhow::Result<Settings> {
    let text = fs::read_to_string(path)?;
    Settings::import(&text)
}

#[cfg(test)]
#[path = "tests/file.rs"]
mod tests;
