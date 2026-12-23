//! The settings file's menu, apart from its dialogs: what it offers,
//! where a copy is saved unless the dialog says otherwise, and writing a
//! copy and reading the settings back from one.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::files;
use crate::settings::Settings;

/// What a copy is called unless it is named otherwise.
pub const EXPORT_NAME: &str = "Plays Settings.json";

/// What the menu offers, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// Show the file in its folder.
    Show,
    Export,
    Import,
    /// Put every setting back as Plays came, once the user says so.
    Reset,
}

impl Item {
    /// What the menu's row says.
    pub fn label(self) -> &'static str {
        match self {
            Self::Show => "Open Folder",
            Self::Export => "Export…",
            Self::Import => "Import…",
            Self::Reset => "Reset to Defaults…",
        }
    }

    /// What its row is tagged with.
    pub fn id(self) -> &'static str {
        match self {
            Self::Show => "settings-file-show",
            Self::Export => "settings-file-export",
            Self::Import => "settings-file-import",
            Self::Reset => "settings-file-reset",
        }
    }

    /// Whether a line goes above it, setting it apart.
    pub fn apart(self) -> bool {
        self == Self::Reset
    }
}

/// What the menu offers: showing the file only where there is one to
/// show, as there isn't with no folder to keep it in.
pub fn items(has_file: bool) -> Vec<Item> {
    let show = has_file.then_some(Item::Show);
    show.into_iter()
        .chain([Item::Export, Item::Import, Item::Reset])
        .collect()
}

/// Where the dialog saving a copy opens: Documents, else home.
pub fn export_folder() -> PathBuf {
    dirs::document_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_default()
}

/// Write `json`, the settings, as a copy at `path`.
pub fn write_copy(path: &Path, json: &str) -> io::Result<()> {
    files::write_theirs(path, json.as_bytes())
}

/// The settings in the copy at `path`.
pub fn read_copy(path: &Path) -> anyhow::Result<Settings> {
    let text = fs::read_to_string(path)?;
    Settings::import(&text)
}

#[cfg(test)]
#[path = "tests/file.rs"]
mod tests;
