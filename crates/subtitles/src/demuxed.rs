//! Subtitles FFmpeg demuxes but has no decoder for, read here from their
//! packets: WebVTT in MP4 (`webvtt::mp4`) and in Matroska
//! (`webvtt::matroska`), and TTML in MP4 (`ttml::mp4`); and MP4 timed
//! text (`mov_text`), whose decoder reads only some of it.

use std::path::Path;

use crate::webvtt::{self, Header};
use crate::{Text, moov, mov_text, ttml};

/// A subtitle stream FFmpeg demuxes but can't decode, or not all of.
#[derive(Clone, Debug, PartialEq)]
pub enum Demuxed {
    /// WebVTT in MP4, its header its sample entry's, where it's given.
    Mp4Webvtt(Header),
    /// WebVTT in Matroska, its header its track's private data.
    MatroskaWebvtt(Header),
    /// TTML in MP4, or in ISMV, as it's tagged.
    Ttml(u32),
    /// MP4 timed text, starting as its sample entry says.
    MovText(mov_text::Entry),
}

impl Demuxed {
    /// The stream whose codec FFmpeg names `codec` (`none` where it names
    /// none), its container tags `tag`, with `extradata`, if it's one read
    /// here.
    pub fn of(codec: &str, tag: u32, extradata: &[u8]) -> Option<Self> {
        match codec {
            "none" if tag == webvtt::mp4::TAG => {
                Some(Self::Mp4Webvtt(webvtt::mp4::header(extradata)))
            }
            "none" if webvtt::matroska::is_header(extradata) => {
                Some(Self::MatroskaWebvtt(webvtt::matroska::header(extradata)))
            }
            "ttml" if tag == ttml::mp4::TAG || tag == ttml::mp4::ISMV_TAG => Some(Self::Ttml(tag)),
            "mov_text" if tag == mov_text::TAG => {
                Some(Self::MovText(mov_text::Entry::read(extradata)))
            }
            _ => None,
        }
    }

    /// It as its stream of ID `id` (FFmpeg's) in the MP4 file at `path`
    /// is, where the file's movie says more of it than FFmpeg gives: read
    /// from the file only then.
    #[must_use]
    pub fn in_file(self, path: &Path, id: i32) -> Self {
        if !self.in_moov() {
            return self;
        }
        let movie = moov::read_file(path);
        match movie.track(id) {
            Some(track) => self.in_track(&movie, track),
            None => self,
        }
    }

    /// Whether its file's movie says more of it than FFmpeg gives
    /// (`in_track`).
    fn in_moov(&self) -> bool {
        matches!(self, Self::Mp4Webvtt(_) | Self::MovText(_))
    }

    /// It as `track`, of `movie`, says it is, where FFmpeg passes that
    /// over: a WebVTT track's header in its sample entry, and where a
    /// timed text track is on the picture.
    fn in_track(self, movie: &moov::Movie, track: &moov::Track) -> Self {
        match self {
            Self::Mp4Webvtt(_) if track.code == *b"wvtt" => {
                Self::Mp4Webvtt(webvtt::mp4::header(&track.entry))
            }
            Self::MovText(entry) if track.code == *b"tx3g" => {
                let moov::Region {
                    x,
                    y,
                    width,
                    height,
                } = track.region;
                Self::MovText(mov_text::Entry {
                    frame: movie.size.map(|picture| mov_text::Frame {
                        picture,
                        region: [x, y, width, height],
                    }),
                    ..entry
                })
            }
            demuxed => demuxed,
        }
    }

    /// Its codec's name, as a track's is shown.
    pub fn codec(&self) -> &'static str {
        match self {
            Self::Mp4Webvtt(_) | Self::MatroskaWebvtt(_) => "webvtt",
            Self::Ttml(_) => "ttml",
            Self::MovText(_) => "mov_text",
        }
    }

    /// What a packet holding `data` shows from `start` till `end`
    /// (seconds; `None` where it's open), `addition` its Matroska block's
    /// (of ID `webvtt::matroska::ADDITION`), in a stream whose ticks last
    /// `tick` seconds (its time base, which timed text's karaoke counts
    /// in): `each` cue's times and texts, in order, none where it shows
    /// nothing. Bytes that aren't UTF-8 are replaced.
    pub fn cues(
        &self,
        data: &[u8],
        addition: Option<&[u8]>,
        (start, end): (f64, Option<f64>),
        tick: f64,
        mut each: impl FnMut(f64, Option<f64>, Vec<Text>),
    ) {
        match self {
            Self::Mp4Webvtt(header) => {
                let texts: Vec<Text> = webvtt::mp4::cues(data)
                    .filter_map(|cue| {
                        header.text(
                            &cue.payload,
                            cue.identifier.as_deref(),
                            cue.settings.as_deref(),
                        )
                    })
                    .collect();
                if !texts.is_empty() {
                    each(start, end, texts);
                }
            }
            Self::MatroskaWebvtt(header) => {
                let addition = addition.map(String::from_utf8_lossy);
                let (settings, identifier) = addition
                    .as_deref()
                    .map_or((None, None), webvtt::matroska::addition);
                if let Some(text) =
                    header.text(&String::from_utf8_lossy(data), identifier, settings)
                {
                    each(start, end, vec![text]);
                }
            }
            Self::Ttml(tag) => {
                for shown in ttml::mp4::sample(data, *tag, (start, end))
                    .into_iter()
                    .flatten()
                {
                    each(shown.start, shown.end, shown.texts);
                }
            }
            Self::MovText(entry) => {
                if let Some(sample) = mov_text::Sample::read(data) {
                    sample.shows(entry, (start, end), tick, |start, end, text| {
                        each(start, end, vec![text]);
                    });
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/demuxed.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/demuxed_properties.rs"]
mod properties;

#[cfg(test)]
#[path = "tests/demuxed_fuzz.rs"]
mod fuzz;
