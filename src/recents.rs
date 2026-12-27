//! Lists of the items that the user used last.
//!
//! There is a list of commands for the command palette, and a list of files
//! and streams for File → Open Recent and Go to…. The newest item is first,
//! and each item is in the list only once. Each list has its own private file,
//! so it is still there after a restart.

use std::borrow::Cow;
use std::collections::HashMap;

use gpui::{App, Global};

use crate::files::{self, Folder};
use media::Source;

/// A list of the last used items, and the file that stores it.
pub struct Recents {
    file: &'static str,
    /// The largest number of items in the list.
    pub kept: usize,
}

/// The commands that the user ran from the command palette, by id.
pub const COMMANDS: Recents = Recents {
    file: "recent-commands.json",
    kept: 8,
};

/// The files and streams that played, by address. See [`note_source`].
pub const FILES: Recents = Recents {
    file: "recent-files.json",
    kept: 20,
};

/// Each list read so far, by its file.
#[derive(Default)]
struct Kept(HashMap<&'static str, Vec<String>>);
impl Global for Kept {}

impl Recents {
    /// Returns the items, with the newest one first. The first call reads the
    /// file.
    pub fn list(&self, cx: &mut App) -> Vec<String> {
        if let Some(list) = cx
            .try_global::<Kept>()
            .and_then(|kept| kept.0.get(self.file))
        {
            return list.clone();
        }
        let list = self.load(cx);
        cx.default_global::<Kept>()
            .0
            .insert(self.file, list.clone());
        list
    }

    /// Puts `item` at the start of the list, and saves the list.
    pub fn note(&self, item: &str, cx: &mut App) {
        let mut list = self.list(cx);
        list.retain(|other| other != item);
        list.insert(0, item.to_owned());
        list.truncate(self.kept);
        self.keep(list, cx);
    }

    /// Removes all items and the file.
    pub fn clear(&self, cx: &mut App) {
        self.keep(Vec::new(), cx);
    }

    fn keep(&self, list: Vec<String>, cx: &mut App) {
        self.save(&list, cx);
        cx.default_global::<Kept>().0.insert(self.file, list);
    }

    /// The list in its file. One not read whole, or not all UTF-8, which
    /// is read as near as it can be, is kept beside it as `NAME.bad`, as
    /// saving over it would lose it; one that can't be read at all is
    /// moved there.
    fn load(&self, cx: &App) -> Vec<String> {
        let Some(path) = Folder::of(cx).file(self.file) else {
            return Vec::new();
        };
        let Some(bytes) = files::read_or_set_aside(&path) else {
            return Vec::new();
        };
        let text = String::from_utf8_lossy(&bytes);
        match serde_json::from_str::<Vec<String>>(&text) {
            Ok(mut list) => {
                if let Cow::Owned(_) = text {
                    files::keep_aside(&path, &bytes, "it isn't all UTF-8");
                }
                list.truncate(self.kept);
                list
            }
            Err(err) => {
                files::keep_aside(&path, &bytes, &err.to_string());
                Vec::new()
            }
        }
    }

    /// Save `list` in its file, soon, off the UI thread.
    fn save(&self, list: &[String], cx: &mut App) {
        let Some(path) = Folder::of(cx).file(self.file) else {
            return;
        };
        match serde_json::to_vec_pretty(list) {
            Ok(text) => files::write_soon(path, text, cx),
            Err(err) => log::warn!("could not save {}: {err}", path.display()),
        }
    }
}

/// Adds `source` to the list of files and streams.
///
/// The list contains the full path of a file, or the complete URL of a stream.
/// The URL can contain a user name and a password.
pub fn note_source(source: &Source, cx: &mut App) {
    let address = match source {
        Source::File(file) => {
            let path = std::path::absolute(file).unwrap_or_else(|_| file.clone());
            media::source::address(&path)
        }
        Source::Url(_) => source.address(),
    };
    FILES.note(&address, cx);
}

/// Returns the name and the location of a file or a stream, as text for the
/// user.
///
/// The location is the folder of a file, or the URL of a stream. The URL has
/// no user name, password and query, because they can be secret.
pub fn shown(address: &str) -> (String, Option<String>) {
    let source = Source::addressed(address);
    let place = match &source {
        Source::File(path) => path.parent().map(files::shown),
        Source::Url(_) => Some(source.to_string()),
    };
    (source.name(), place)
}

/// Calls `changed` after each change of a list.
pub fn observe(cx: &mut App, changed: impl FnMut(&mut App) + 'static) {
    cx.observe_global::<Kept>(changed).detach();
}

/// Removes the lists from memory, so that the next use reads the files again.
/// This imitates a new start of the app.
#[cfg(test)]
pub fn forget(cx: &mut App) {
    if cx.has_global::<Kept>() {
        cx.remove_global::<Kept>();
    }
}

#[cfg(test)]
#[path = "tests/recents.rs"]
mod tests;
