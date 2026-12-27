//! Reads subtitle streams that FFmpeg can demux but not completely decode.
//!
//! They are WebVTT in MP4 and Matroska, TTML in MP4, and MP4 timed text.
//! FFmpeg has a decoder for MP4 timed text, but the decoder ignores a part of
//! the format.
//!
//! 1. Recognize the stream with [`Demuxed::of`].
//! 2. For an MP4 file on disk, add the details of the file with
//!    [`Demuxed::with_file_details`].
//! 3. Read each packet with [`Demuxed::cues`].

use std::path::Path;

use crate::webvtt::{self, Header};
use crate::{Text, moov, mov_text, ttml};

/// A subtitle stream whose packets this crate reads.
#[derive(Clone, Debug, PartialEq)]
pub enum Demuxed {
    /// WebVTT in MP4, with its header.
    ///
    /// The header is empty until [`Demuxed::with_file_details`] reads it, if
    /// FFmpeg does not give it.
    Mp4Webvtt(Header),
    /// WebVTT in Matroska or WebM, with its header.
    MatroskaWebvtt(Header),
    /// TTML in MP4 or in Smooth Streaming files (ISMV), with the tag that
    /// tells them apart.
    ///
    /// The tags are [`ttml::mp4::TAG`] and [`ttml::mp4::ISMV_TAG`].
    Ttml(u32),
    /// MP4 timed text, with the description of its default style and box.
    MovText(mov_text::Entry),
}

impl Demuxed {
    /// Returns the stream if this crate reads its packets.
    ///
    /// `codec` is the FFmpeg name of the codec, or `"none"` if FFmpeg has no
    /// name for it. `tag` is the codec tag of the container, and `extradata`
    /// is the configuration data of the stream.
    ///
    /// Returns `None` for all other streams, which FFmpeg decodes.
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

    /// Returns the stream with the details that only the MP4 file has.
    ///
    /// They are the header of a WebVTT track, and the place of a timed text
    /// track on the picture. `id` is the ID of the stream in FFmpeg. For other
    /// streams, the function does not open the file. If the file cannot be
    /// read, the stream does not change.
    #[must_use]
    pub fn with_file_details(self, path: &Path, id: i32) -> Self {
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

    /// Returns the name of the codec, for example `"webvtt"`.
    pub fn codec(&self) -> &'static str {
        match self {
            Self::Mp4Webvtt(_) | Self::MatroskaWebvtt(_) => "webvtt",
            Self::Ttml(_) => "ttml",
            Self::MovText(_) => "mov_text",
        }
    }

    /// Reads one packet and calls `each` with the start, the end and the texts
    /// of each cue.
    ///
    /// `data` is the contents of the packet. `addition` is the extra data of a
    /// Matroska block with the ID [`webvtt::matroska::ADDITION`], if there is
    /// any. `start` and `end` are the times of the packet in seconds, and an
    /// `end` of `None` means that it is not known. `tick` is the length of one
    /// time unit of the stream, in seconds.
    ///
    /// The cues are in order, and their times are in seconds. `each` is not
    /// called if the packet shows nothing. Bytes that are not valid UTF-8 are
    /// replaced.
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
