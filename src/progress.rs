//! Remembers the position in each file, so that a file continues there when
//! the user opens it again.
//!
//! This is the setting Playback → Resume files where they were left. For each
//! file, the app also remembers the tracks and the adjustments ([`Kept`]). It
//! keeps them for [`KEEP_DAYS`] days. If the position is near the start or the
//! end of the file, the file starts from its beginning, but with the same
//! tracks and adjustments.
//!
//! The file `progress.json` next to the settings stores the positions. The app
//! writes it when a block closes or plays another file, every [`SAVE_EVERY`]
//! while files are open, and when the app quits.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui::{App, Global};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::equalizer::BlockEqualizer;
use crate::files::{self, Folder};
use crate::settings::Settings;
use media::Effects;
use media::added::Added;
use media::fitting::Speed;
use media::framing::Adjustments;
use media::loudness::Measured;
use media::picking::Picked;

/// How many days the app remembers a position after the file last played.
pub const KEEP_DAYS: u64 = 30;
/// The time between two automatic saves while files are open.
pub const SAVE_EVERY: Duration = Duration::from_secs(10);
/// Before this far in a file is barely begun, or before `MARGIN` of it,
/// whichever comes first.
const BEGUN: f64 = 10.0;
/// The share of a file at either end where it is barely begun, or nearly
/// over.
const MARGIN: f64 = 0.05;

/// The tracks, the adjustments and the added files of a file.
#[derive(Clone, PartialEq, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    #[serde(skip_serializing_if = "Picked::is_empty")]
    pub picked: Picked,
    #[serde(with = "picture", skip_serializing_if = "picture::is_plain")]
    pub picture: Adjustments,
    /// The delay of the sound, in seconds. If it is negative, the sound comes
    /// before the picture.
    #[serde(skip_serializing_if = "is_zero")]
    pub audio_delay: f64,
    #[serde(skip_serializing_if = "is_zero")]
    pub subtitle_delay: f64,
    /// The speed of the subtitles. The times of the subtitles change by this
    /// factor before the delay is added.
    #[serde(with = "speed", skip_serializing_if = "speed::is_as_timed")]
    pub subtitle_speed: Speed,
    /// The sound effects that are on, if they are not the ones that Settings
    /// give to new blocks. This does not include the equalizer.
    #[serde(with = "effects", skip_serializing_if = "Option::is_none")]
    pub effects: Option<Effects>,
    /// The equalizer, if it is not the one in Settings.
    #[serde(skip_serializing_if = "is_as_in_settings")]
    pub equalizer: BlockEqualizer,
    /// The loudness that was measured of the sound.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measured: Option<Measured>,
    /// The files that the user added for their sound or their subtitles, in
    /// order.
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

fn is_as_in_settings(equalizer: &BlockEqualizer) -> bool {
    *equalizer == BlockEqualizer::default()
}

/// The sound effects as they're saved: all but the equalizer, which is beside
/// them.
mod effects {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use media::Effects;

    #[derive(Default, Serialize, Deserialize)]
    #[serde(default)]
    struct Saved {
        night_mode: bool,
        dialogue_boost: bool,
        same_loudness: bool,
        skip_silence: bool,
    }

    pub fn serialize<S: Serializer>(effects: &Option<Effects>, to: S) -> Result<S::Ok, S::Error> {
        let saved = effects.map(|effects| Saved {
            night_mode: effects.night_mode,
            dialogue_boost: effects.dialogue_boost,
            same_loudness: effects.same_loudness,
            skip_silence: effects.skip_silence,
        });
        saved.serialize(to)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Effects>, D::Error> {
        let saved = Option::<Saved>::deserialize(from)?;
        Ok(saved.map(|saved| Effects {
            night_mode: saved.night_mode,
            dialogue_boost: saved.dialogue_boost,
            same_loudness: saved.same_loudness,
            skip_silence: saved.skip_silence,
            ..Effects::default()
        }))
    }
}

/// A picture's adjustments as they're saved: turned and mirrored, and the
/// aspect ratio and crop by the names the menus give them, left out once
/// the menus give none.
mod picture {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use media::Orientation;
    use media::framing::{ASPECT_RATIOS, Adjustments, CROPS, Ratio};
    use media::hdr::ColorFormat;
    use media::sphere::Projection;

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
        #[serde(skip_serializing_if = "Option::is_none")]
        projection: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        color_format: Option<String>,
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
            projection: (adjustments.projection).map(|projection| projection.key().to_owned()),
            color_format: (adjustments.colors).map(|colors| colors.key().to_owned()),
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
            projection: (saved.projection).and_then(|key| Projection::from_key(&key)),
            colors: (saved.color_format).and_then(|key| ColorFormat::from_key(&key)),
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

/// The positions of all files, by path.
#[derive(Default)]
pub struct Progress {
    files: HashMap<String, Spot>,
    /// It changed since it was saved.
    changed: bool,
}

impl Global for Progress {}

/// The position of a file that a block plays.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub file: PathBuf,
    /// The position, in seconds.
    pub position: f64,
    /// The duration, in seconds.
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
    /// Reads the positions from `folder`, without those that are too old.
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

/// Remembers the positions in `notes`, if the setting is on. If `save` is
/// `true`, also writes them to the disk soon.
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

/// Returns the position of `file` in seconds, if the settings allow it to
/// continue.
///
/// `in_playlist` tells whether the file is part of a playlist, because there
/// is a separate setting for it. Returns `None` if there is no position, or if
/// it is older than [`KEEP_DAYS`] days.
pub fn recall(file: &Path, in_playlist: bool, cx: &App) -> Option<f64> {
    if !resumes(in_playlist, cx) {
        return None;
    }
    cx.try_global::<Progress>()?.recall(file, now())
}

/// Returns the tracks and adjustments of `file`, if the settings allow it to
/// continue.
///
/// `in_playlist` tells whether the file is part of a playlist. If there are
/// none, the result has the default values.
pub fn kept(file: &Path, in_playlist: bool, cx: &App) -> Kept {
    if !resumes(in_playlist, cx) {
        return Kept::default();
    }
    cx.try_global::<Progress>()
        .map(|progress| progress.kept(file, now()))
        .unwrap_or_default()
}

/// Removes everything that is saved for all files, also from the disk, and
/// returns the number of files that it was saved for.
///
/// The app calls this when the user clears it, or turns the setting off. A
/// file that is open now keeps its position, tracks and adjustments. While the
/// setting is on, the next save includes them again.
pub fn forget_all(cx: &mut App) -> usize {
    let forgotten = std::mem::take(cx.default_global::<Progress>());
    if let Some(path) = Folder::of(cx).file(FILE) {
        files::remove_soon(files::with_suffix(&path, ".bad"), cx);
        files::remove_soon(path, cx);
    }
    forgotten.files.len()
}

#[cfg(test)]
#[path = "tests/progress.rs"]
mod tests;
