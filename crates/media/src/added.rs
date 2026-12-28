//! Audio and subtitle files that the user adds to a video by hand.
//!
//! An added file can be anywhere and can have any name. Its audio or subtitle
//! streams become extra tracks after the tracks of the video. These tracks
//! play from their own file, and their times count as the times of the video.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};

use super::decoder::open_file;
use super::external;
use super::loudness;
use super::tracks::{FileStream, Track, TrackKind};

/// A file that was added to a video by hand.
///
/// The value can be stored, so that the file is added again when the video
/// opens again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Added {
    /// The path of the file.
    #[serde(with = "super::source::as_address")]
    pub path: PathBuf,
    /// The kind of tracks that the file adds.
    pub kind: AddedKind,
}

/// The kind of tracks that an added file adds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AddedKind {
    /// The audio streams of the file.
    Audio,
    /// The subtitle streams of the file.
    Subtitles,
}

impl AddedKind {
    /// Returns the kind that adds tracks of `kind`, or `None` for video
    /// tracks, which cannot be added.
    pub fn of(kind: TrackKind) -> Option<Self> {
        match kind {
            TrackKind::Audio => Some(Self::Audio),
            TrackKind::Subtitle => Some(Self::Subtitles),
            TrackKind::Video => None,
        }
    }

    /// Returns the kind of the tracks that the file adds.
    pub fn track_kind(self) -> TrackKind {
        match self {
            Self::Audio => TrackKind::Audio,
            Self::Subtitles => TrackKind::Subtitle,
        }
    }
}

impl Added {
    /// Returns the tracks that the file adds to `video`, as [`tracks`] does.
    ///
    /// If the file adds no tracks, this writes the reason to the log and
    /// returns an empty list. It opens the file, which can take a while.
    pub fn tracks(&self, video: Option<&Path>) -> Vec<Track> {
        tracks(&self.path, self.kind.track_kind(), video)
            .inspect_err(|err| log::warn!("{}: not adding it: {err:#}", self.path.display()))
            .unwrap_or_default()
    }
}

/// Returns the tracks of `kind` that the file at `path` adds to a video.
///
/// `video` is the path of the file that plays, or `None` if the video is not a
/// file. The name of a subtitle file can set the language and title of its
/// tracks, as for subtitle files beside a video. An audio track without a
/// language and a title gets the file name as its title.
///
/// This opens the file, which can take a while.
///
/// # Errors
///
/// Returns an error if the file cannot be read or has no streams of `kind`
/// that can be decoded. Also returns an error if `kind` is
/// [`TrackKind::Video`].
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
    let mut tracks: Vec<Track> = input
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
    loudness::tag_only_track(&input, &mut tracks);
    Ok(tracks)
}

#[cfg(test)]
#[path = "tests/added.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/added_samples.rs"]
mod samples;
