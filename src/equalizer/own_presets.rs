//! The equalizer presets of the user, each in a file of its own.
//!
//! The files are in the folder `equalizer-presets` in the folder of the app,
//! and have the text format of Equalizer APO. The name of a file, without its
//! `.txt`, is the name of the preset. The user can add, change and remove the
//! files at any time, so the app reads the folder again each time that it
//! shows or looks up a preset ([`OwnPresets::refresh`]).

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use gpui::{App, Global};

use super::presets::{MAX_NAME_BYTES, Preset, own_name, presets};
use crate::files::{self, Folder};
use media::{Bands, PresetFormat};

/// The folder with the files, in the folder of the app.
const FOLDER: &str = "equalizer-presets";
const EXTENSION: &str = "txt";
/// The largest file that is read, in bytes. A preset has a few hundred.
const MAX_BYTES: u64 = 1 << 20;

/// The presets of the user, by name.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OwnPresets {
    /// Where their files are. Without it, in tests and smoke runs, they're
    /// only kept here.
    folder: Option<PathBuf>,
    /// Each file that has a preset's name.
    files: BTreeMap<String, Kept>,
}

impl Global for OwnPresets {}

/// A file, as it was read.
#[derive(Clone, Debug, PartialEq)]
struct Kept {
    /// What tells whether it changed since. Without it, it's read each time.
    stamp: Option<Stamp>,
    /// What it says; `None` if it has no preset.
    bands: Option<Bands>,
}

/// Which file it is, when it changed last, and how long it is.
type Stamp = (u64, i64, i64, u64);

impl OwnPresets {
    /// Reads the presets in `folder`, the folder of the app.
    pub fn load(folder: &Folder) -> Self {
        let mut presets = Self {
            folder: folder.file(FOLDER),
            files: BTreeMap::new(),
        };
        presets.read_again();
        presets
    }

    /// Returns the presets, as they were when the folder was read last.
    pub fn of(cx: &App) -> &Self {
        cx.global()
    }

    /// Reads the files that changed since the folder was read last.
    ///
    /// Observers of this global run only if a preset changed.
    pub fn refresh(cx: &mut App) {
        let mut presets = Self::of(cx).clone();
        presets.read_again();
        if presets != *Self::of(cx) {
            cx.set_global(presets);
        }
    }

    /// Returns the name and the bands of each preset, sorted by name.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Bands)> {
        (self.files.iter()).filter_map(|(name, kept)| Some((name.as_str(), kept.bands?)))
    }

    /// Returns the folder with the files. Creates it if necessary.
    ///
    /// # Errors
    ///
    /// Returns an error if there is no folder and it cannot be created.
    pub fn folder(cx: &App) -> io::Result<PathBuf> {
        let folder = Self::of(cx).folder.clone();
        let folder = folder.ok_or_else(|| io::Error::other("Plays keeps no files"))?;
        fs::create_dir_all(&folder)?;
        Ok(folder)
    }

    /// Saves `bands` as the preset `name`. This replaces the preset with
    /// exactly this name. If there is none, it replaces one whose name differs
    /// only in upper and lower case.
    ///
    /// Get `name` from [`own_name`].
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be written.
    pub fn save(name: &str, bands: Bands, cx: &mut App) -> io::Result<()> {
        Self::refresh(cx);
        let mut presets = Self::of(cx).clone();
        let is_same = |own: &&String| own.to_lowercase() == name.to_lowercase();
        if !presets.files.contains_key(name)
            && let Some(before) = presets.files.keys().find(is_same).cloned()
        {
            // Its file takes the new name first: where case makes no
            // difference, the two names are of one file.
            if let (Some(from), Some(to)) = (presets.path(&before), presets.path(name)) {
                fs::rename(from, to)?;
            }
            if let Some(kept) = presets.files.remove(&before) {
                presets.files.insert(name.to_owned(), kept);
            }
        }
        if let Some(path) = presets.path(name)
            && presets
                .files
                .get(name)
                .is_some_and(|kept| kept.bands.is_none())
        {
            // Not a preset, so the user doesn't see that it would go.
            fs::rename(&path, files::with_suffix(&path, ".bad"))?;
        }
        presets.keep(name, bands, bands.to_preset_file().as_bytes())?;
        cx.set_global(presets);
        Ok(())
    }

    /// Copies the preset in the file at `path` to the presets, and returns it.
    ///
    /// A file of Equalizer APO is copied as it is. One of another program
    /// becomes a file of Equalizer APO with the same bands.
    ///
    /// The preset gets the name of the file, with a number if there is already
    /// a different preset with this name. The file stays as it is.
    ///
    /// # Errors
    ///
    /// Returns the reason, for the user, if the file has no preset, more than
    /// one, or cannot be read or copied.
    pub fn add_file(path: &Path, cx: &mut App) -> Result<Preset, String> {
        let shown = files::name(path);
        let cant = |why: String| format!("Can't load {shown}: {why}");
        let bytes = read(path).map_err(|err| cant(err.to_string()))?;
        let bands = bands_in(&bytes).map_err(cant)?;
        Self::refresh(cx);
        let mut own = Self::of(cx).clone();
        let (name, is_there) = free_name(&name_for(path), bands, &own);
        if !is_there {
            let text = match PresetFormat::of(&bytes) {
                PresetFormat::EqualizerApo => bytes,
                _ => bands.to_preset_file().into_bytes(),
            };
            (own.keep(&name, bands, &text)).map_err(|err| cant(err.to_string()))?;
            cx.set_global(own);
        }
        Ok(Preset {
            name,
            bands,
            own: true,
        })
    }

    /// Deletes the preset `name` and its file.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be deleted.
    pub fn delete(name: &str, cx: &mut App) -> io::Result<()> {
        let mut presets = Self::of(cx).clone();
        if let Some(path) = presets.path(name) {
            match fs::remove_file(path) {
                Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
                _ => {}
            }
        }
        presets.files.remove(name);
        cx.set_global(presets);
        Ok(())
    }

    /// The file of the preset `name`.
    fn path(&self, name: &str) -> Option<PathBuf> {
        let folder = self.folder.as_ref()?;
        Some(folder.join(format!("{name}.{EXTENSION}")))
    }

    /// Keep `bands` as the preset `name`, whose file says `text`.
    fn keep(&mut self, name: &str, bands: Bands, text: &[u8]) -> io::Result<()> {
        let mut stamp = None;
        if let Some(path) = self.path(name) {
            files::write_whole(&path, text)?;
            stamp = stamp_of(&path);
        }
        let bands = Some(bands);
        self.files.insert(name.to_owned(), Kept { stamp, bands });
        Ok(())
    }

    /// Read the files that changed; those gone are forgotten.
    fn read_again(&mut self) {
        let Some(folder) = &self.folder else {
            return;
        };
        let entries = match fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                self.files.clear();
                return;
            }
            Err(err) => {
                // The files can still be there, so what they said stays.
                log::warn!("could not read {}: {err}", folder.display());
                return;
            }
        };
        let found = entries.flatten().filter_map(|entry| {
            let path = entry.path();
            let name = name_of(&path)?;
            // Only a file is read: a pipe would never end.
            let stamp = stamp_of(&path)?;
            let kept = match self.files.get(&name) {
                Some(kept) if kept.stamp == Some(stamp) => kept.clone(),
                _ => kept_at(&path, stamp),
            };
            Some((name, kept))
        });
        self.files = found.collect();
    }
}

/// Reads the preset in the file at `path`, and returns its name and its bands.
///
/// The file can be one of any program that [`OwnPresets::add_file`] takes. This
/// function does not add it to the presets of the user.
///
/// # Errors
///
/// Returns the reason, for the user, if the file has no preset, more than one,
/// or cannot be read.
pub fn read_preset(path: &Path) -> Result<(String, Bands), String> {
    let bytes = read(path).map_err(|err| err.to_string())?;
    Ok((name_for(path), bands_in(&bytes)?))
}

/// The name of the preset in the file at `path`, if it can have one.
fn name_of(path: &Path) -> Option<String> {
    let extension = path.extension()?;
    let name = path.file_stem()?.to_str()?;
    let is_name =
        extension.eq_ignore_ascii_case(EXTENSION) && own_name(name).as_deref() == Ok(name);
    is_name.then(|| name.to_owned())
}

/// The stamp of the file at `path`; `None` if it's no file.
fn stamp_of(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok().filter(fs::Metadata::is_file)?;
    Some((meta.ino(), meta.ctime(), meta.ctime_nsec(), meta.len()))
}

/// What the file at `path` with this `stamp` says. Why it has no preset is
/// logged.
fn kept_at(path: &Path, stamp: Stamp) -> Kept {
    let (stamp, bands) = match read(path) {
        Ok(bytes) => (Some(stamp), bands_in(&bytes)),
        // It can be read later, without a change that shows.
        Err(err) => (None, Err(err.to_string())),
    };
    let bands = bands
        .inspect_err(|why| log::warn!("no equalizer preset in {}: {why}", path.display()))
        .ok();
    Kept { stamp, bands }
}

/// All of the file at `path`, unless it's larger than a preset ever is.
fn read(path: &Path) -> io::Result<Vec<u8>> {
    if !fs::metadata(path)?.is_file() {
        return Err(io::Error::other("it's not a file"));
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(io::Error::other("it's too large for a preset"));
    }
    Ok(bytes)
}

/// The bands that a file with `bytes` says.
fn bands_in(bytes: &[u8]) -> Result<Bands, String> {
    Bands::from_preset_file(bytes).map_err(|err| err.to_string())
}

/// What to call the preset in the file at `path`: as the file, without its
/// extension and what no preset's name can have.
fn name_for(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let shown = network::shown_name(&stem);
    let shown = shown.trim_start_matches(|letter: char| letter == '.' || letter.is_whitespace());
    if shown.is_empty() { "Preset" } else { shown }.to_owned()
}

/// What to call a preset with these `bands`, and whether it's there already:
/// `base`, with a number once a different preset has that name.
fn free_name(base: &str, bands: Bands, own: &OwnPresets) -> (String, bool) {
    let taken = presets(own);
    for number in 1_u64.. {
        let end = match number {
            1 => String::new(),
            _ => format!(" {number}"),
        };
        let start = &base[..base.floor_char_boundary(MAX_NAME_BYTES - end.len())];
        let name = format!("{}{end}", start.trim_end());
        let is_same = |other: &str| other.to_lowercase() == name.to_lowercase();
        match taken.iter().find(|preset| is_same(&preset.name)) {
            Some(preset) if preset.own && preset.bands == bands => {
                return (preset.name.clone(), true);
            }
            // A file without a preset stays too.
            None if !own.files.keys().any(|file| is_same(file)) => return (name, false),
            _ => {}
        }
    }
    unreachable!("there's always a number no preset has")
}

#[cfg(test)]
impl OwnPresets {
    /// Presets with no folder: each name, and its bands.
    pub fn holding<'a>(presets: impl IntoIterator<Item = (&'a str, Bands)>) -> Self {
        let kept = |bands| Kept {
            stamp: None,
            bands: Some(bands),
        };
        let files = presets.into_iter();
        Self {
            folder: None,
            files: files
                .map(|(name, bands)| (name.to_owned(), kept(bands)))
                .collect(),
        }
    }
}

#[cfg(test)]
#[path = "tests/own_presets.rs"]
mod tests;
