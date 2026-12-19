//! Which groups are folded to their headings in the windows whose groups
//! fold: the console windows' and the telemetry window's. Every window of
//! a kind folds the same groups. They're kept in a file in the app's
//! folder, for the next launch.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

use gpui::{App, Context, Global, SharedString};
use ui::components::FormGroup;

use crate::files::{self, Folder};

/// The file they're kept in: the titles of the groups folded, by the kind
/// of window.
const FILE: &str = "folded-groups.json";

/// A kind of window whose groups fold, by its name in the file.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Folds(&'static str);

/// The console windows', of every block.
pub const CONSOLE: Folds = Folds("console");
/// The telemetry window's, which only a debug build has.
#[cfg(any(debug_assertions, test))]
pub const TELEMETRY: Folds = Folds("telemetry");

/// The groups folded, read from the file the first time.
#[derive(Default)]
struct Kept(BTreeMap<String, BTreeSet<String>>);
impl Global for Kept {}

impl Folds {
    /// A group titled `title` that folds as this kind keeps it, and keeps
    /// it as it's folded or opened. Its heading is tagged `fold-TITLE`.
    pub fn group(self, title: &'static str, cx: &mut App) -> FormGroup {
        let open = !self.folded(title, cx);
        FormGroup::new().title(title).foldable(
            SharedString::from(format!("fold-{title}")),
            open,
            move |&open, _, cx| self.fold(title, open, cx),
        )
    }

    /// Whether the group titled `title` is folded.
    pub fn folded(self, title: &str, cx: &mut App) -> bool {
        kept(cx)
            .0
            .get(self.0)
            .is_some_and(|folded| folded.contains(title))
    }

    /// Fold the group titled `title`, or open it, in every window of this
    /// kind, and keep that.
    pub fn fold(self, title: &str, open: bool, cx: &mut App) {
        let mut all = kept(cx).0.clone();
        let folded = all.entry(self.0.to_owned()).or_default();
        let changed = match open {
            true => folded.remove(title),
            false => folded.insert(title.to_owned()),
        };
        if !changed {
            return;
        }
        if folded.is_empty() {
            all.remove(self.0);
        }
        save(&all, cx);
        cx.set_global(Kept(all));
    }
}

/// Draw `view` again whenever a group is folded or opened, in any window.
pub fn observe<V: 'static>(cx: &mut Context<V>) {
    cx.observe_global::<Kept>(|_, cx| cx.notify()).detach();
}

fn kept(cx: &mut App) -> &Kept {
    if !cx.has_global::<Kept>() {
        let read = load(cx);
        cx.set_global(Kept(read));
    }
    cx.global::<Kept>()
}

/// The groups folded in the file. One not read whole, or not all UTF-8,
/// which is read as near as it can be, is kept beside it as `NAME.bad`,
/// as saving over it would lose it; one that can't be read at all is
/// moved there.
fn load(cx: &App) -> BTreeMap<String, BTreeSet<String>> {
    let Some(path) = Folder::of(cx).file(FILE) else {
        return BTreeMap::new();
    };
    let Some(bytes) = files::read_or_set_aside(&path) else {
        return BTreeMap::new();
    };
    let text = String::from_utf8_lossy(&bytes);
    match serde_json::from_str(&text) {
        Ok(folded) => {
            if let Cow::Owned(_) = text {
                files::keep_aside(&path, &bytes, "it isn't all UTF-8");
            }
            folded
        }
        Err(err) => {
            files::keep_aside(&path, &bytes, &err.to_string());
            BTreeMap::new()
        }
    }
}

/// Save `folded` in the file, soon, off the UI thread.
fn save(folded: &BTreeMap<String, BTreeSet<String>>, cx: &mut App) {
    let Some(path) = Folder::of(cx).file(FILE) else {
        return;
    };
    match serde_json::to_vec_pretty(folded) {
        Ok(text) => files::write_soon(path, text, cx),
        Err(err) => log::warn!("could not save {}: {err}", path.display()),
    }
}

/// Forget what's folded, as the next launch starts: it's read from the
/// file again.
#[cfg(test)]
pub fn forget(cx: &mut App) {
    if cx.has_global::<Kept>() {
        cx.remove_global::<Kept>();
    }
}

#[cfg(test)]
#[path = "tests/folded.rs"]
mod tests;
