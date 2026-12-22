//! What was used lately, the latest first, each once: the commands run
//! from the palette, which it lists first, and the files and streams
//! played, which File → Open Recent and Go to… offer. Each list is kept in
//! a file of its own in the app's folder, for the next launch.

use std::borrow::Cow;
use std::collections::HashMap;

use gpui::{App, Global};

use crate::files::{self, Folder};
use media::Source;

/// A list of what was used lately, and the file it's kept in.
pub struct Recents {
    file: &'static str,
    /// How many it keeps.
    pub kept: usize,
}

/// The ids of the commands run from the palette.
pub const COMMANDS: Recents = Recents {
    file: "recent-commands.json",
    kept: 8,
};

/// The files and streams played, each by its address (`note_source`).
pub const FILES: Recents = Recents {
    file: "recent-files.json",
    kept: 20,
};

/// Each list read so far, by its file.
#[derive(Default)]
struct Kept(HashMap<&'static str, Vec<String>>);
impl Global for Kept {}

impl Recents {
    /// What was used lately, the latest first, read from its file the
    /// first time.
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

    /// Note that `item` was used, first now, and keep it.
    pub fn note(&self, item: &str, cx: &mut App) {
        let mut list = self.list(cx);
        list.retain(|other| other != item);
        list.insert(0, item.to_owned());
        list.truncate(self.kept);
        self.keep(list, cx);
    }

    /// Forget them all, the file too.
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

/// Note `source` among the files and streams played lately, by its address
/// (`Source::address`), which opens it again: a file's full path, or a
/// stream's URL, whole, with any user and password in it.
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

/// What the file or stream `address` names is shown as: its name, and
/// where it is, a file's folder, or a stream's URL without its user,
/// password and query, which may be secret.
pub fn shown(address: &str) -> (String, Option<String>) {
    let source = Source::addressed(address);
    let place = match &source {
        Source::File(path) => path.parent().map(files::shown),
        Source::Url(_) => Some(source.to_string()),
    };
    (source.name(), place)
}

/// Call `changed` whenever a list changes.
pub fn observe(cx: &mut App, changed: impl FnMut(&mut App) + 'static) {
    cx.observe_global::<Kept>(changed).detach();
}

/// Forget every list, as the next launch starts: they're read from their
/// files again.
#[cfg(test)]
pub fn forget(cx: &mut App) {
    if cx.has_global::<Kept>() {
        cx.remove_global::<Kept>();
    }
}

#[cfg(test)]
#[path = "tests/recents.rs"]
mod tests;
