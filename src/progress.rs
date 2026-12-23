//! Settings → Playback → Resume files where they were left: where each
//! file was when it last played, and how it was set to play (`Kept`), kept
//! for `KEEP_DAYS` days, so it starts there, as it was, when opened again.
//! A file barely begun, or played nearly to its end, starts over, as it
//! was set to play. Saved to `progress.json` beside the
//! settings as blocks close or play another file, every `SAVE_EVERY` while
//! files are open, and as the app quits: off the UI thread, but as it
//! quits.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{App, Global};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::files::{self, Folder};
use crate::settings::Settings;
use media::added::Added;
use media::fitting::Speed;
use media::framing::Adjustments;
use media::picking::Picked;

/// How long a file's place is kept since it last played.
pub const KEEP_DAYS: u64 = 30;
/// How often the places of the files open are noted and saved.
pub const SAVE_EVERY: Duration = Duration::from_secs(10);
/// Before this far in a file is barely begun, or before `MARGIN` of it,
/// whichever comes first.
const BEGUN: f64 = 10.0;
/// The share of a file at either end where it is barely begun, or nearly
/// over.
const MARGIN: f64 = 0.05;

/// How a file was set to play: the tracks picked in it, how its picture
/// was adjusted, its delays, and the files added to it.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    #[serde(skip_serializing_if = "Picked::is_empty")]
    pub picked: Picked,
    #[serde(with = "picture", skip_serializing_if = "picture::is_plain")]
    pub picture: Adjustments,
    /// Seconds the sound is heard after the picture, and subtitles show
    /// after their times (negative: before).
    #[serde(skip_serializing_if = "is_zero")]
    pub audio_delay: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub subtitle_delay: f64,
    /// What its subtitles' times are multiplied by before their delay.
    #[serde(with = "speed", skip_serializing_if = "speed::is_as_timed")]
    pub subtitle_speed: Speed,
    /// The files added to it, in turn, for their sound or subtitles.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub added: Vec<Added>,
}

impl Kept {
    fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

/// A picture's adjustments as they're saved: turned and mirrored, and the
/// aspect ratio and crop by the names the menus give them, left out once
/// the menus give none.
mod picture {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use media::Orientation;
    use media::framing::{ASPECT_RATIOS, Adjustments, CROPS, Ratio};

    #[derive(Default, Serialize, Deserialize)]
    #[serde(default)]
    struct Saved {
        #[serde(skip_serializing_if = "is_upright")]
        turns: u8,
        #[serde(skip_serializing_if = "is_upright")]
        mirrored: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        aspect_ratio: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        crop: Option<String>,
    }

    fn is_upright<T: Default + PartialEq>(value: &T) -> bool {
        *value == T::default()
    }

    pub fn is_plain(adjustments: &Adjustments) -> bool {
        *adjustments == Adjustments::default()
    }

    pub fn serialize<S: Serializer>(adjustments: &Adjustments, to: S) -> Result<S::Ok, S::Error> {
        let name = |ratio: Option<Ratio>| ratio.map(|ratio| ratio.name.to_owned());
        Saved {
            turns: adjustments.orientation.clockwise_turns(),
            mirrored: adjustments.orientation.is_mirrored(),
            aspect_ratio: name(adjustments.aspect),
            crop: name(adjustments.crop),
        }
        .serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Adjustments, D::Error> {
        let saved = Saved::deserialize(from)?;
        let named = |name: Option<String>, ratios: &[Ratio]| {
            let name = name?;
            ratios.iter().find(|ratio| ratio.name == name).copied()
        };
        Ok(Adjustments {
            orientation: Orientation::new(i32::from(saved.turns), saved.mirrored),
            aspect: named(saved.aspect_ratio, &ASPECT_RATIOS),
            crop: named(saved.crop, &CROPS),
        })
    }
}

/// Subtitles' speed as it's saved: the frame rate they were timed for and
/// the video's, by the names the speeds tried give them (`speeds`); as
/// they're timed where those give none.
mod speed {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use media::fitting::{Speed, speeds};

    #[derive(Serialize, Deserialize)]
    struct Saved {
        from: String,
        to: String,
    }

    pub fn is_as_timed(speed: &Speed) -> bool {
        *speed == Speed::AsTimed
    }

    pub fn serialize<S: Serializer>(speed: &Speed, to: S) -> Result<S::Ok, S::Error> {
        let (from, to_rate) = match *speed {
            Speed::Rates { from, to, .. } => (from, to),
            Speed::AsTimed => ("", ""),
        };
        Saved {
            from: from.to_owned(),
            to: to_rate.to_owned(),
        }
        .serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Speed, D::Error> {
        let saved = Saved::deserialize(from)?;
        Ok(speeds()
            .into_iter()
            .find(|speed| {
                matches!(speed, Speed::Rates { from, to, .. }
                    if *from == saved.from && *to == saved.to)
            })
            .unwrap_or_default())
    }
}

/// Where a file was, and how it was set to play.
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
struct Spot {
    /// Seconds into it, unless it starts over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    position: Option<f64>,
    /// When it last played there, in seconds since 1970.
    played: u64,
    #[serde(flatten)]
    kept: Kept,
}

/// Where each file was, by its path.
#[derive(Default)]
pub struct Progress {
    files: HashMap<String, Spot>,
    /// It changed since it was saved.
    changed: bool,
}

impl Global for Progress {}

/// A file's place, as a block has it.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub file: PathBuf,
    /// Where it is, in seconds.
    pub position: f64,
    /// How long it is.
    pub duration: f64,
    pub kept: Kept,
}

/// The places' file, in the app's folder beside the settings.
const FILE: &str = "progress.json";

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// A file's key: its whole path, however it was opened, as
/// `media::source::address` has it.
fn key(file: &Path) -> String {
    media::source::address(&std::path::absolute(file).unwrap_or_else(|_| file.to_owned()))
}

/// Whether `spot` played within `KEEP_DAYS` of `now`.
fn fresh(spot: &Spot, now: u64) -> bool {
    now.saturating_sub(spot.played) <= KEEP_DAYS * 24 * 60 * 60
}

/// Whether a file at `position` of `duration` starts there again: it isn't
/// barely begun, nor nearly over.
fn worth_resuming(position: f64, duration: f64) -> bool {
    duration > 0.0
        && position >= BEGUN.min(duration * MARGIN)
        && position <= duration * (1.0 - MARGIN)
}

/// The places in the file at `path`, by file, each read by itself: with one
/// that can't be, the others are, and the file is kept aside.
fn read(path: &Path) -> HashMap<String, Spot> {
    let saved: HashMap<String, Value> = files::read_json(path);
    let all = saved.len();
    let places: HashMap<String, Spot> = saved
        .into_iter()
        .filter_map(|(file, spot)| Some((file, serde_json::from_value(spot).ok()?)))
        .collect();
    let lost = all - places.len();
    if lost > 0
        && let Ok(bytes) = fs::read(path)
    {
        files::keep_aside(
            path,
            &bytes,
            &format!("{lost} of {all} places can't be read"),
        );
    }
    places
}

impl Progress {
    /// The places saved in `folder`, but those too old.
    pub fn load(folder: &Folder) -> Self {
        let files = folder.file(FILE).map(|path| read(&path));
        let files = files.unwrap_or_default();
        let mut progress = Self {
            files,
            changed: false,
        };
        progress.forget_old(now());
        progress
    }

    fn note(&mut self, note: &Note, now: u64) {
        let key = key(&note.file);
        let position = worth_resuming(note.position, note.duration).then_some(note.position);
        if position.is_none() && note.kept.is_empty() {
            self.changed |= self.files.remove(&key).is_some();
            return;
        }
        // Left as it was: it didn't play since.
        if self
            .files
            .get(&key)
            .is_some_and(|spot| spot.position == position && spot.kept == note.kept)
        {
            return;
        }
        self.files.insert(
            key,
            Spot {
                position,
                played: now,
                kept: note.kept.clone(),
            },
        );
        self.changed = true;
    }

    fn spot(&self, file: &Path, now: u64) -> Option<&Spot> {
        self.files.get(&key(file)).filter(|spot| fresh(spot, now))
    }

    fn recall(&self, file: &Path, now: u64) -> Option<f64> {
        self.spot(file, now)?.position
    }

    fn kept(&self, file: &Path, now: u64) -> Kept {
        self.spot(file, now)
            .map(|spot| spot.kept.clone())
            .unwrap_or_default()
    }

    fn forget_old(&mut self, now: u64) {
        let before = self.files.len();
        self.files.retain(|_, spot| fresh(spot, now));
        self.changed |= self.files.len() != before;
    }

    /// The places to save, if they changed since they were taken last.
    fn take_unsaved(&mut self) -> Option<Vec<u8>> {
        if !self.changed {
            return None;
        }
        self.forget_old(now());
        self.changed = false;
        serde_json::to_vec(&self.files)
            .inspect_err(|err| log::warn!("could not save the places: {err}"))
            .ok()
    }
}

/// Note where files are, as Settings say to, and save the places if
/// `save`: soon, off the UI thread.
pub fn note(notes: impl IntoIterator<Item = Note>, save: bool, cx: &mut App) {
    if !cx.global::<Settings>().resume_files {
        return;
    }
    let progress = cx.default_global::<Progress>();
    let now = now();
    for note in notes {
        progress.note(&note, now);
    }
    if save
        && let Some(contents) = progress.take_unsaved()
        && let Some(path) = Folder::of(cx).file(FILE)
    {
        files::write_soon(path, contents, cx);
    }
}

/// Whether files resume, as Settings say: one in a playlist
/// (`in_playlist`) only if they say so too.
fn resumes(in_playlist: bool, cx: &App) -> bool {
    let settings = cx.global::<Settings>();
    settings.resume_files && (settings.resume_in_playlists || !in_playlist)
}

/// Where `file` was, if Settings say to resume it, in a playlist or not
/// (`in_playlist`), and it played within `KEEP_DAYS`.
pub fn recall(file: &Path, in_playlist: bool, cx: &App) -> Option<f64> {
    if !resumes(in_playlist, cx) {
        return None;
    }
    cx.try_global::<Progress>()?.recall(file, now())
}

/// How `file` was set to play, if Settings say to resume it, in a
/// playlist or not (`in_playlist`), and it played within `KEEP_DAYS`.
pub fn kept(file: &Path, in_playlist: bool, cx: &App) -> Kept {
    if !resumes(in_playlist, cx) {
        return Kept::default();
    }
    cx.try_global::<Progress>()
        .map(|progress| progress.kept(file, now()))
        .unwrap_or_default()
}

/// Forget every file's place, the saved ones too, and those kept aside, as
/// Settings stop keeping them.
pub fn forget_all(cx: &mut App) {
    cx.set_global(Progress::default());
    if let Some(path) = Folder::of(cx).file(FILE) {
        files::remove_soon(files::with_suffix(&path, ".bad"), cx);
        files::remove_soon(path, cx);
    }
}

#[cfg(test)]
#[path = "tests/progress.rs"]
mod tests;
