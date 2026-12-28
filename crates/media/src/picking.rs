//! The choice of the audio and subtitle tracks when a file opens.
//!
//! [`Wanted`] looks for a track in this order:
//!
//! 1. The track that the user picked in this file before.
//! 2. A track in a language that the user picked in the file that played
//!    before ([`Carried`]).
//! 3. A track in one of the preferred languages, in their order.
//! 4. A track that the file marks as default or forced, or a subtitle file
//!    next to the video.
//! 5. For subtitles, the forced events of a bitmap track in the language of
//!    the audio.
//!
//! Forced events are the subtitles that must always show, for example for
//! lines in a foreign language. Bitmap subtitles are pictures and not text, as
//! on Blu-ray discs and DVDs.

use serde::{Deserialize, Serialize};

use super::added::Added;
use super::loudness::Measured;
use super::tracks::{Track, TrackKind, same_language};

/// The tracks that the user picked in a file.
///
/// Store it, and use it when the file opens again. It does not contain the
/// video track, because few files have more than one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Picked {
    /// The index of the audio track. `None` means that the user picked no
    /// audio track.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio: Option<usize>,
    /// The subtitles that the user picked. `None` means that the user picked
    /// nothing, and [`Subtitles::Off`] means that the user hid the subtitles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subtitles: Option<Subtitles>,
}

/// The subtitles that the user picked in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Subtitles {
    /// No subtitles.
    Off,
    /// The subtitle track with this index.
    Track(usize),
    /// Only the forced events of the subtitle track with this index.
    Forced(usize),
}

/// The subtitles to show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Showing {
    /// The index of the subtitle track.
    pub index: usize,
    /// Whether only the forced events of the track show.
    pub forced: bool,
}

impl Picked {
    /// Returns `true` if the user picked nothing.
    pub fn is_empty(&self) -> bool {
        self.audio.is_none() && self.subtitles.is_none()
    }

    /// Records that the user picked track `index` of this kind.
    ///
    /// For subtitles, `None` records that the user hid them. For audio, `None`
    /// changes nothing. Video tracks are ignored.
    pub fn pick(&mut self, kind: TrackKind, index: Option<usize>) {
        match kind {
            TrackKind::Audio => self.audio = index.or(self.audio),
            TrackKind::Subtitle => {
                self.subtitles = Some(index.map_or(Subtitles::Off, Subtitles::Track));
            }
            TrackKind::Video => {}
        }
    }

    /// Records that the user picked subtitle track `index`. If `alone` is
    /// `true`, only its forced events show.
    pub fn pick_forced(&mut self, index: usize, alone: bool) {
        self.subtitles = Some(if alone {
            Subtitles::Forced(index)
        } else {
            Subtitles::Track(index)
        });
    }
}

/// The languages that the user picked in earlier files, for the next file that
/// plays in their place.
///
/// Each language is the last one picked in any of these files. If the user
/// picks nothing in a file, the language from before it stays.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Carried {
    /// The language of the audio. `None` means that there is no choice to
    /// carry.
    pub audio: Option<String>,
    /// The language of the subtitles, or that they are hidden. `None` means
    /// that there is no choice to carry.
    pub subtitles: Option<Shown>,
}

/// The choice of subtitles to carry to another file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shown {
    /// The subtitles are hidden.
    Off,
    /// Subtitles in this language, as a language code.
    In(String),
    /// Only the forced events of bitmap subtitles in this language, as a
    /// language code.
    Forced(String),
}

impl Carried {
    /// Returns the choice to carry on from a file.
    ///
    /// `picked` is what the user picked in the file, and `tracks` are the
    /// tracks of the file. A picked track replaces the language from before.
    /// If the language of that track is not known, there is no language to
    /// carry.
    #[must_use]
    pub fn updated_by(self, picked: Picked, tracks: &[Track]) -> Self {
        let language = |kind, index| {
            tracks
                .iter()
                .find(|t| t.kind == kind && t.index == index)
                .and_then(|t| t.language.clone())
        };
        let audio = match picked.audio {
            Some(index) => language(TrackKind::Audio, index),
            None => self.audio,
        };
        let subtitles = match picked.subtitles {
            Some(Subtitles::Off) => Some(Shown::Off),
            Some(Subtitles::Track(index)) => language(TrackKind::Subtitle, index).map(Shown::In),
            Some(Subtitles::Forced(index)) => {
                language(TrackKind::Subtitle, index).map(Shown::Forced)
            }
            None => self.subtitles,
        };
        Self { audio, subtitles }
    }
}

/// The tracks to look for when a file opens.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wanted {
    /// The tracks that the user picked in this file before.
    pub picked: Picked,
    /// The preferred languages of the audio, as language codes. The first one
    /// is preferred most.
    pub audio_languages: Vec<String>,
    /// The preferred languages of the subtitles, as language codes. The first
    /// one is preferred most.
    pub subtitle_languages: Vec<String>,
    /// The language in which to show only the forced events of bitmap
    /// subtitles, carried from the file that played before.
    pub forced_language: Option<String>,
    /// The files that the user added to this file before. They are added again
    /// in this order, after the subtitle files next to it.
    pub added: Vec<Added>,
    /// The loudness that was measured of a track of this file before.
    pub measured: Option<Measured>,
}

/// Whether `track` is in `language`.
fn in_language(track: &Track, language: &str) -> bool {
    track
        .language
        .as_deref()
        .is_some_and(|its| same_language(its, language))
}

/// The whole subtitles in `language` to show, which aren't forced ones: those
/// of a file next to the video first, then the default ones, then the first.
fn whole_in<'t>(tracks: &'t [Track], language: &str) -> Option<&'t Track> {
    best(tracks, |track| in_language(track, language))
}

/// As `whole_in`, of those that are `right`.
fn best(tracks: &[Track], right: impl Fn(&Track) -> bool) -> Option<&Track> {
    let whole =
        || (tracks.iter()).filter(|t| t.kind == TrackKind::Subtitle && !t.forced && right(t));
    whole()
        .find(|t| t.file.is_some())
        .or_else(|| whole().find(|t| t.default))
        .or_else(|| whole().next())
}

/// Returns the index of the subtitle track that has every line, for a viewer
/// who did not understand one. `audio` is the index of the audio track that
/// plays.
///
/// The track is in the first of `languages` that the file has, or else in the
/// language of the audio, or else in any language. Returns `None` if the file
/// has only forced subtitles, or none.
pub fn whole_subtitles(
    languages: &[String],
    tracks: &[Track],
    audio: Option<usize>,
) -> Option<usize> {
    let spoken = || {
        let audio =
            (tracks.iter()).find(|t| t.kind == TrackKind::Audio && Some(t.index) == audio)?;
        whole_in(tracks, audio.language.as_deref()?)
    };
    (languages.iter())
        .find_map(|language| whole_in(tracks, language))
        .or_else(spoken)
        .or_else(|| best(tracks, |_| true))
        .map(|track| track.index)
}

/// `languages` with `language` first, and not again after.
fn first(languages: &mut Vec<String>, language: &str) {
    languages.retain(|its| !same_language(its, language));
    languages.insert(0, language.to_owned());
}

impl Wanted {
    /// Adds the choice `carried` from the file that played before.
    ///
    /// The tracks that the user picked in this file stay first. The carried
    /// languages come next, before the preferred languages. If the subtitles
    /// were hidden, they are hidden here too, unless the user picked subtitles
    /// in this file.
    #[must_use]
    pub fn carrying(mut self, carried: &Carried) -> Self {
        if let Some(language) = &carried.audio {
            first(&mut self.audio_languages, language);
        }
        match &carried.subtitles {
            Some(Shown::Off) => {
                self.picked.subtitles.get_or_insert(Subtitles::Off);
            }
            Some(Shown::In(language)) => first(&mut self.subtitle_languages, language),
            Some(Shown::Forced(language)) => self.forced_language = Some(language.clone()),
            None => {}
        }
        self
    }

    /// Returns the index of the audio track to play.
    ///
    /// This is the track that the user picked before, if the file has it.
    /// Otherwise it is a track in the first preferred language that the file
    /// has. In that language, the default track comes before the first track.
    ///
    /// Returns `None` if no track fits. The file then decides which track
    /// plays.
    pub fn audio_track(&self, tracks: &[Track]) -> Option<usize> {
        let audio = || tracks.iter().filter(|t| t.kind == TrackKind::Audio);
        if let Some(index) = self.picked.audio
            && audio().any(|t| t.index == index)
        {
            return Some(index);
        }
        self.audio_languages.iter().find_map(|language| {
            let spoken = || audio().filter(|t| in_language(t, language));
            spoken()
                .find(|t| t.default)
                .or_else(|| spoken().next())
                .map(|t| t.index)
        })
    }

    /// Returns the subtitles to show, or `None` for no subtitles. `audio` is
    /// the index of the audio track that plays.
    ///
    /// The method uses the first of these that the file has:
    ///
    /// 1. The subtitles that the user picked before. The result is `None` if
    ///    the user hid them.
    /// 2. The forced events of bitmap subtitles in the carried language.
    /// 3. A track in the first preferred language that the file has. There, a
    ///    subtitle file next to the video comes first, then the default track,
    ///    then the first track. Forced tracks come last.
    /// 4. A subtitle file next to the video.
    /// 5. The default track, or else a forced track.
    /// 6. The forced events of bitmap subtitles in the language of the audio.
    pub fn subtitle_track(&self, tracks: &[Track], audio: Option<usize>) -> Option<Showing> {
        let subtitles = || tracks.iter().filter(|t| t.kind == TrackKind::Subtitle);
        let whole = |t: &Track| Showing {
            index: t.index,
            forced: false,
        };
        let forced = |t: &Track| Showing {
            index: t.index,
            forced: true,
        };
        match self.picked.subtitles {
            Some(Subtitles::Off) => return None,
            Some(Subtitles::Track(index)) => {
                if let Some(track) = subtitles().find(|t| t.index == index) {
                    return Some(whole(track));
                }
            }
            Some(Subtitles::Forced(index)) => {
                if let Some(track) = subtitles().find(|t| t.index == index && t.marks_forced()) {
                    return Some(forced(track));
                }
            }
            None => {}
        }
        // Its default track in `language`, else its first.
        let bitmaps = |language: &str| {
            let written = || subtitles().filter(|t| t.marks_forced() && in_language(t, language));
            written().find(|t| t.default).or_else(|| written().next())
        };
        if let Some(track) = self.forced_language.as_deref().and_then(bitmaps) {
            return Some(forced(track));
        }
        let preferred = self.subtitle_languages.iter().find_map(|language| {
            whole_in(tracks, language).or_else(|| subtitles().find(|t| in_language(t, language)))
        });
        let files = || subtitles().filter(|t| t.file.is_some() && !t.forced);
        let spoken = || {
            let audio = tracks
                .iter()
                .find(|t| t.kind == TrackKind::Audio && Some(t.index) == audio)?;
            bitmaps(audio.language.as_deref()?)
        };
        preferred
            .or_else(|| files().find(|t| t.default))
            .or_else(|| files().next())
            .or_else(|| subtitles().find(|t| t.default))
            .or_else(|| subtitles().find(|t| t.forced))
            .map(whole)
            .or_else(|| spoken().map(forced))
    }
}

#[cfg(test)]
#[path = "tests/picking.rs"]
mod tests;
