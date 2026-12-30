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

use serde::de::IgnoredAny;
use serde::{Deserialize, Deserializer, Serialize};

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
    /// The subtitles that the user picked or hid. `None` means that the user
    /// did neither.
    #[serde(
        deserialize_with = "subtitles_if_readable",
        skip_serializing_if = "Option::is_none"
    )]
    pub subtitles: Option<Subtitles>,
}

/// The subtitles that the user picked or hid in a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subtitles {
    /// The index of the subtitle track. If the subtitles are hidden, this is
    /// the track that showed last.
    pub track: usize,
    /// How much of the track shows.
    #[serde(default, skip_serializing_if = "Visibility::is_whole")]
    pub visibility: Visibility,
}

/// How much of a subtitle track shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    /// The whole track.
    #[default]
    Whole,
    /// Only the forced events of the track.
    Forced,
    /// Nothing, because the user hid the subtitles.
    Hidden,
}

impl Visibility {
    /// Returns `true` if the whole track shows.
    fn is_whole(&self) -> bool {
        *self == Self::Whole
    }
}

/// Reads the subtitles picked, or none if they can't be read, so that what is
/// kept beside them is not lost with them.
fn subtitles_if_readable<'de, D: Deserializer<'de>>(
    from: D,
) -> Result<Option<Subtitles>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Saved {
        Readable(Subtitles),
        Unreadable(IgnoredAny),
    }
    Ok(match Saved::deserialize(from)? {
        Saved::Readable(subtitles) => Some(subtitles),
        Saved::Unreadable(_) => None,
    })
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

    /// Records that the user picked track `index` of this kind. Video tracks
    /// are ignored.
    pub fn pick(&mut self, kind: TrackKind, index: usize) {
        match kind {
            TrackKind::Audio => self.audio = Some(index),
            TrackKind::Subtitle => self.pick_forced(index, false),
            TrackKind::Video => {}
        }
    }

    /// Records that the user picked subtitle track `track`. If `alone` is
    /// `true`, only its forced events show.
    pub fn pick_forced(&mut self, track: usize, alone: bool) {
        let visibility = if alone {
            Visibility::Forced
        } else {
            Visibility::Whole
        };
        self.subtitles = Some(Subtitles { track, visibility });
    }

    /// Records that the user hid the subtitles while subtitle track `track`
    /// showed.
    pub fn hide_subtitles(&mut self, track: usize) {
        self.subtitles = Some(Subtitles {
            track,
            visibility: Visibility::Hidden,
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
    /// The subtitles. `None` means that there is no choice to carry.
    pub subtitles: Option<CarriedSubtitles>,
}

/// The choice of subtitles to carry to another file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CarriedSubtitles {
    /// The language of the subtitles, as a language code. If they are hidden,
    /// this is the language of the ones that showed last. `None` means that
    /// it is not known, and only hidden subtitles are carried without it.
    pub language: Option<String>,
    /// How much of the subtitles shows. Only bitmap subtitles can show their
    /// forced events alone.
    pub visibility: Visibility,
}

impl Carried {
    /// Returns the choice to carry on from a file.
    ///
    /// `picked` is what the user picked in the file, and `tracks` are the
    /// tracks of the file. A picked track replaces the language from before.
    /// If the language of that track is not known, there is no language to
    /// carry. Hidden subtitles stay hidden also then.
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
            Some(Subtitles { track, visibility }) => {
                let language = language(TrackKind::Subtitle, track);
                (language.is_some() || visibility == Visibility::Hidden).then_some(
                    CarriedSubtitles {
                        language,
                        visibility,
                    },
                )
            }
            None => self.subtitles,
        };
        Self { audio, subtitles }
    }

    /// Returns the languages in which to look for subtitles, best first.
    ///
    /// The carried language comes first, even if the subtitles are hidden. The
    /// `preferred` languages come next.
    #[must_use]
    pub fn subtitle_languages(&self, preferred: &[String]) -> Vec<String> {
        let mut languages = preferred.to_vec();
        let carried = self.subtitles.as_ref();
        if let Some(language) = carried.and_then(|carried| carried.language.as_deref()) {
            first(&mut languages, language);
        }
        languages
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
    /// The choice of subtitles carried from the file that played before.
    pub carried_subtitles: Option<CarriedSubtitles>,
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
        if let Some(CarriedSubtitles {
            language: Some(language),
            visibility: Visibility::Whole,
        }) = &carried.subtitles
        {
            first(&mut self.subtitle_languages, language);
        }
        self.carried_subtitles.clone_from(&carried.subtitles);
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
    ///    the user hid them, in this file or, with nothing picked in it, in
    ///    the file that played before.
    /// 2. The forced events of bitmap subtitles in the carried language, if
    ///    only these showed in the file that played before.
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
        let carried = self.carried_subtitles.as_ref();
        let carried_as = |visibility| carried.filter(|its| its.visibility == visibility);
        if let Some(Subtitles { track, visibility }) = self.picked.subtitles {
            let picked = subtitles().find(|t| t.index == track);
            match visibility {
                Visibility::Hidden => return None,
                Visibility::Whole => {
                    if let Some(track) = picked {
                        return Some(whole(track));
                    }
                }
                Visibility::Forced => {
                    if let Some(track) = picked.filter(|t| t.marks_forced()) {
                        return Some(forced(track));
                    }
                }
            }
        } else if carried_as(Visibility::Hidden).is_some() {
            return None;
        }
        // Its default track in `language`, else its first.
        let bitmaps = |language: &str| {
            let written = || subtitles().filter(|t| t.marks_forced() && in_language(t, language));
            written().find(|t| t.default).or_else(|| written().next())
        };
        let forced_language =
            carried_as(Visibility::Forced).and_then(|carried| carried.language.as_deref());
        if let Some(track) = forced_language.and_then(bitmaps) {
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
