//! A file's tracks to pick from, as the tracks menu and the track reel
//! list them, and the shortcuts go through them.

use super::Block;
use crate::media::decoder::MediaInfo;
use crate::media::tracks::TrackKind;

impl Block {
    /// What the tracks menu calls each of its file's tracks of `kind`, in
    /// order: none till the file's known.
    pub fn track_labels(&self, kind: TrackKind) -> Vec<String> {
        let Some(info) = self.player().info() else {
            return Vec::new();
        };
        info.tracks(kind)
            .enumerate()
            .map(|(at, track)| track.label(at + 1))
            .collect()
    }
}

/// A track to pick, in the menu or on the reel.
pub(super) struct TrackChoice {
    /// `None` for no subtitles.
    pub(super) index: Option<usize>,
    /// Which of its kind it is, from 1, as the track commands count them;
    /// `None` for no subtitles.
    pub(super) number: Option<usize>,
    pub(super) label: String,
    /// Its codec and format.
    pub(super) detail: Option<String>,
}

pub(super) fn track_heading(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Video => "Video",
        TrackKind::Audio => "Audio",
        TrackKind::Subtitle => "Subtitles",
    }
}

/// A kind's tracks, and for subtitles "Off" before them.
pub(super) fn track_choices(info: &MediaInfo, kind: TrackKind) -> Vec<TrackChoice> {
    let off = (kind == TrackKind::Subtitle).then(|| TrackChoice {
        index: None,
        number: None,
        label: "Off".to_owned(),
        detail: None,
    });
    off.into_iter()
        .chain(info.tracks(kind).enumerate().map(|(i, track)| TrackChoice {
            index: Some(track.index),
            number: Some(i + 1),
            label: track.label(i + 1),
            detail: Some(track.detail()),
        }))
        .collect()
}

/// Whether the tracks menu has anything in it: for a video, which sound
/// and subtitle files can be added to; else tracks to pick from,
/// subtitles, or more than one video or audio track.
pub(super) fn has_track_choice(info: &MediaInfo) -> bool {
    info.has_video
        || info.tracks(TrackKind::Subtitle).next().is_some()
        || info.tracks(TrackKind::Audio).count() > 1
        || info.tracks(TrackKind::Video).count() > 1
}

/// Whether the subtitles showing are bitmaps whose events FFmpeg marks
/// forced, which can show alone.
pub(super) fn shows_forced(info: &MediaInfo) -> bool {
    info.subtitle_track.is_some_and(|index| {
        info.tracks(TrackKind::Subtitle)
            .any(|track| track.index == index && track.marks_forced())
    })
}
