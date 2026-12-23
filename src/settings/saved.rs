//! Where the settings are kept: read from and written to their file,
//! leniently, a value it can't take costing only itself.

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use gpui::App;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use super::Settings;
use crate::files::{self, Folder};

/// Which Plays' settings a file holds, written in it as `version`, so a
/// file from a later Plays isn't saved over by this one.
pub const VERSION: u64 = 2;
/// The settings' file, in the app's folder.
const FILE: &str = "settings.json";

impl Settings {
    /// Where the settings are saved: in the app's folder, so nowhere in
    /// tests and smoke runs, which must never read or write the real ones.
    pub fn path(cx: &App) -> Option<PathBuf> {
        Folder::of(cx).file(FILE)
    }

    /// The settings saved in `folder`, or the defaults.
    pub fn load(folder: &Folder) -> Self {
        folder
            .file(FILE)
            .map_or_else(Self::default, |path| Self::load_from(&path))
    }

    /// The settings in `path`, each value read on its own: one a setting
    /// can't take leaves just that setting as Plays starts it out. A file
    /// not read whole, not all UTF-8, which is read as near as it can be,
    /// or from a later Plays, whose settings this one would lose saving
    /// over it, is kept beside it as `settings.json.bad`; one that can't be
    /// read at all is moved there.
    pub(super) fn load_from(path: &Path) -> Self {
        let Some(bytes) = files::read_or_set_aside(path) else {
            return Self::default();
        };
        let text = String::from_utf8_lossy(&bytes);
        let mut wrong = Vec::new();
        if let Cow::Owned(_) = text {
            wrong.push("it isn't all UTF-8".to_owned());
        }
        let settings = match serde_json::from_str(&text) {
            Ok(Value::Object(mut fields)) => {
                let version = fields.remove("version").and_then(|v| v.as_u64());
                if let Some(version) = version.filter(|version| *version > VERSION) {
                    wrong.push(format!("it's from a later Plays (version {version})"));
                }
                let (settings, unread) = leniently(fields);
                wrong.extend(unread.iter().map(|at| format!("{at} can't be read")));
                settings
            }
            Ok(_) => {
                wrong.push("it isn't settings".into());
                Self::default()
            }
            Err(err) => {
                wrong.push(err.to_string());
                Self::default()
            }
        };
        if !wrong.is_empty() {
            files::keep_aside(path, &bytes, &wrong.join(", "));
        }
        settings
    }

    /// The settings `keys` name, at the top of the file in `folder`, read
    /// as `load` reads them, and the rest as Plays starts them out: for
    /// the command line, which needs few of them, and leaves the file as
    /// it is, however it reads.
    pub fn load_only(folder: &Folder, keys: &[&str]) -> Self {
        let Some(bytes) = folder.file(FILE).and_then(|path| std::fs::read(path).ok()) else {
            return Self::default();
        };
        let Ok(Value::Object(mut fields)) = serde_json::from_str(&String::from_utf8_lossy(&bytes))
        else {
            return Self::default();
        };
        fields.retain(|key, _| keys.contains(&key.as_str()));
        leniently(fields).0
    }

    /// Save them in the app's folder, soon, off the UI thread, as a full
    /// flush can take a while: several saves in a row are written once.
    pub fn save(&self, cx: &mut App) {
        if let Some(path) = Self::path(cx)
            && let Some(json) = self.to_save()
        {
            files::write_soon(path, json, cx);
        }
    }

    /// Save the app's settings in their file now, as it's about to be
    /// shown, after any save under way, and in place of any waiting.
    pub fn save_now(cx: &mut App) {
        if let Some(path) = Self::path(cx)
            && let Some(json) = cx.global::<Self>().to_save()
        {
            files::write_now(path, json, cx);
        }
    }

    /// What to save, or nothing where they can't be written as JSON: the
    /// file stays as it was.
    fn to_save(&self) -> Option<Vec<u8>> {
        self.to_json()
            .inspect_err(|err| log::error!("could not save the settings: {err}"))
            .ok()
            .map(String::into_bytes)
    }

    /// The settings as their file holds them, this Plays' version first.
    pub fn to_json(&self) -> serde_json::Result<String> {
        #[derive(Serialize)]
        struct File<'a> {
            version: u64,
            #[serde(flatten)]
            settings: &'a Settings,
        }
        let file = File {
            version: VERSION,
            settings: self,
        };
        serde_json::to_string_pretty(&file)
    }

    /// Settings from a file someone picked, such as one exported: a JSON
    /// object with some of the settings in it, and the defaults for the
    /// rest. Read as they're loaded, each value on its own: one this Plays
    /// can't take, as from a later one, leaves just that setting as it
    /// starts out. One with none of them in it is some other file.
    pub fn import(text: &str) -> anyhow::Result<Self> {
        let value: serde_json::Value = serde_json::from_str(text)?;
        let known = serde_json::to_value(Self::default())?;
        let (Value::Object(mut fields), Some(known)) = (value, known.as_object()) else {
            anyhow::bail!("It isn't a Plays settings file.");
        };
        if !fields.keys().any(|key| known.contains_key(key)) {
            anyhow::bail!("It isn't a Plays settings file.");
        }
        fields.remove("version");
        let (settings, unread) = leniently(fields);
        if !unread.is_empty() {
            log::warn!("importing settings: {} can't be read", unread.join(", "));
        }
        Ok(settings)
    }
}

/// `fields` laid over `T` as it starts out, each value kept only if `T`
/// still reads with it; and where those it couldn't keep were, in the
/// order they come. All at once first, as a file is mostly read whole:
/// only where that won't read, in halves, down to a value at a time.
fn leniently<T: Default + Serialize + DeserializeOwned>(
    fields: Map<String, Value>,
) -> (T, Vec<String>) {
    let mut read = serde_json::to_value(T::default()).unwrap_or_default();
    let mut values = Vec::new();
    if let Some(known) = read.as_object() {
        laid(known, &[], fields, &mut values);
    }
    let mut unread = Vec::new();
    lay_over::<T>(&mut read, values, &mut unread);
    (T::deserialize(&read).unwrap_or_default(), unread)
}

/// A value of the file, where it goes; once laid over, what was there,
/// to put back.
struct Laid {
    path: Vec<String>,
    key: String,
    value: Option<Value>,
}

impl Laid {
    /// Swap it with what's at its place in `root`: twice, as it was.
    fn swap(&mut self, root: &mut Value) {
        let Some(here) = object_at(root, &self.path) else {
            return;
        };
        self.value = match self.value.take() {
            Some(value) => here.insert(self.key.clone(), value),
            None => here.remove(&self.key),
        };
    }

    /// Where it is, as its keys joined by dots.
    fn at(&self) -> String {
        let mut at = self.path.join(".");
        if !at.is_empty() {
            at.push('.');
        }
        at + &self.key
    }
}

/// Each value of `fields`, at `path`, into `values`: going into those
/// objects `known`, what's at `path` as `T` starts out, has too.
fn laid(
    known: &Map<String, Value>,
    path: &[String],
    fields: Map<String, Value>,
    values: &mut Vec<Laid>,
) {
    for (key, value) in fields {
        match (value, known.get(&key)) {
            (Value::Object(inner), Some(Value::Object(known))) => {
                laid(known, &[path, &[key]].concat(), inner, values);
            }
            (value, _) => values.push(Laid {
                path: path.to_vec(),
                key,
                value: Some(value),
            }),
        }
    }
}

/// Lay `values` over `root`, keeping them if `T` reads the whole with
/// them (`reads_whole`), else each half on its own, down to one alone,
/// which is put back and noted in `unread`.
fn lay_over<T: Serialize + DeserializeOwned>(
    root: &mut Value,
    mut values: Vec<Laid>,
    unread: &mut Vec<String>,
) {
    if values.is_empty() {
        return;
    }
    values.iter_mut().for_each(|value| value.swap(root));
    if reads_whole::<T>(root) {
        return;
    }
    values.iter_mut().rev().for_each(|value| value.swap(root));
    if let [one] = values.as_slice() {
        unread.push(one.at());
        return;
    }
    let second = values.split_off(values.len() / 2);
    lay_over::<T>(root, values, unread);
    lay_over::<T>(root, second, unread);
}

#[cfg(test)]
thread_local! {
    /// How many times `reads_whole` read something, on this thread.
    static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Whether `T` reads `value`, and reads again what it writes of it: a
/// number too big for its setting reads as infinity, which JSON can't hold.
fn reads_whole<T: Serialize + DeserializeOwned>(value: &Value) -> bool {
    #[cfg(test)]
    READS.with(|reads| reads.set(reads.get() + 1));
    T::deserialize(value)
        .ok()
        .and_then(|read| serde_json::to_value(read).ok())
        .is_some_and(|written| T::deserialize(&written).is_ok())
}

fn object_at<'a>(root: &'a mut Value, path: &[String]) -> Option<&'a mut Map<String, Value>> {
    path.iter()
        .try_fold(root, |value, key| value.get_mut(key))?
        .as_object_mut()
}

#[cfg(test)]
#[path = "tests/saved.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/saved_properties.rs"]
mod properties;
