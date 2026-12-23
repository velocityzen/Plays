//! Files added by hand to what plays, from anywhere and whatever they're
//! called: a subtitle file's subtitles, or a sound file's audio, as tracks
//! after its own, which play as those of the subtitle files beside a video
//! do, from their own file, its times the video's.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

use super::decoder::open_file;
use super::external;
use super::tracks::{FileStream, Track, TrackKind};

/// A file added to what plays, to add again as it opens again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Added {
    #[serde(with = "super::source::as_address")]
    pub path: PathBuf,
    /// What it was added for.
    pub kind: AddedKind,
}

/// What a file was added for: its audio or its subtitles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddedKind {
    Audio,
    Subtitles,
}

impl AddedKind {
    /// What it was added for, of tracks of `kind`; none for video.
    pub fn of(kind: TrackKind) -> Option<Self> {
        match kind {
            TrackKind::Audio => Some(Self::Audio),
            TrackKind::Subtitle => Some(Self::Subtitles),
            TrackKind::Video => None,
        }
    }

    pub fn track_kind(self) -> TrackKind {
        match self {
            Self::Audio => TrackKind::Audio,
            Self::Subtitles => TrackKind::Subtitle,
        }
    }
}

impl Added {
    /// Its tracks, as it adds them to `video` (`tracks`), none if it adds
    /// none, saying why.
    pub fn tracks(&self, video: Option<&Path>) -> Vec<Track> {
        tracks(&self.path, self.kind.track_kind(), video)
            .inspect_err(|err| log::warn!("{}: not adding it: {err:#}", self.path.display()))
            .unwrap_or_default()
    }
}

/// The tracks of `kind` the file at `path` adds to `video`, the file that
/// plays, if it is one: its subtitles, as its name says too, as those
/// beside a video are; or its audio. Opening it to see can take a while.
/// An error says why it adds none.
pub fn tracks(path: &Path, kind: TrackKind, video: Option<&Path>) -> Result<Vec<Track>> {
    match kind {
        TrackKind::Subtitle => external::added(path, video),
        TrackKind::Audio => audio(path),
        TrackKind::Video => bail!("only audio and subtitles can be added"),
    }
}

/// The audio streams of the file at `path`, called as it is where they
/// don't say what they are.
fn audio(path: &Path) -> Result<Vec<Track>> {
    let input = open_file(path, ffmpeg_next::Dictionary::new()).context("FFmpeg can't read it")?;
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned());
    let tracks: Vec<Track> = input
        .streams()
        .filter_map(|stream| Track::of(&stream))
        .filter(|track| track.kind == TrackKind::Audio)
        .map(|mut track| {
            track.file = Some(FileStream {
                path: path.to_owned(),
                stream: track.index,
            });
            if track.language.is_none() && track.title.is_none() {
                track.title.clone_from(&name);
            }
            track
        })
        .collect();
    if tracks.is_empty() {
        bail!("it has no sound FFmpeg can decode");
    }
    Ok(tracks)
}

#[cfg(test)]
#[path = "tests/added.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/added_samples.rs"]
mod samples;
