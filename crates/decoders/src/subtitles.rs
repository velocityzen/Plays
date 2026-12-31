//! Reads the packets of subtitle tracks as styled text.
//!
//! The result is a [`Text`] of the `subtitles` crate, or bitmaps for the
//! formats that contain pictures. There are three ways to read a track:
//!
//! - FFmpeg decodes most text formats to lines in the ASS format. [`Words`]
//!   reads them with the styles from the header of the track.
//! - SubRip, WebVTT and SAMI are read directly from the packets, because
//!   FFmpeg loses a part of their content. [`Words`] does this too.
//! - FFmpeg has no complete decoder for WebVTT in MP4 and Matroska, for TTML
//!   in MP4, and for MP4 timed text. Use [`demuxed_of`] and [`demuxed_cues`]
//!   for these.

use std::borrow::Cow;
use std::slice;
use std::sync::Arc;

use ffmpeg::codec::subtitle::{Bitmap, Rect};
use ffmpeg::{Packet, codec};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::SubtitleText;
use subtitles::ass::{self, Defaults, Script};
use subtitles::demuxed::Demuxed;
use subtitles::sami::{self, Synced};
use subtitles::srt;
use subtitles::text::parse_plain;
use subtitles::webvtt::{self, CueBox, Sheet, matroska};
use subtitles::{Fonts, Text};

/// A decoded subtitle. Its memory is freed when it is dropped.
pub struct Decoded(pub ffmpeg::Subtitle);

impl Decoded {
    /// Creates a subtitle without content.
    pub fn empty() -> Self {
        Self(ffmpeg::Subtitle::new())
    }

    /// Returns the bitmaps of the subtitle. Each one comes with its index
    /// among all parts of the subtitle.
    pub fn bitmaps(&self) -> impl Iterator<Item = (usize, Bitmap<'_>)> {
        let rects = self.0.rects().enumerate();
        rects.filter_map(|(at, rect)| match rect {
            Rect::Bitmap(bitmap) => Some((at, bitmap)),
            _ => None,
        })
    }
}

impl Drop for Decoded {
    fn drop(&mut self) {
        // SAFETY: frees what the decoder allocated for this subtitle (and
        // nothing if it allocated nothing); the struct is zeroed afterwards.
        unsafe { ffmpeg::ffi::avsubtitle_free(self.0.as_mut_ptr()) };
    }
}

/// Returns `true` if a track of this codec has its own styles, which is the
/// case for ASS and SSA.
pub fn is_styled(id: codec::Id) -> bool {
    matches!(id, codec::Id::ASS | codec::Id::SSA)
}

/// Returns a reader for a track that FFmpeg cannot decode completely, or
/// `None` for all other tracks.
pub fn demuxed_of(parameters: &codec::Parameters) -> Option<Demuxed> {
    Demuxed::of(
        parameters.id().name(),
        ffmpeg_safe::codec_tag(parameters),
        ffmpeg_safe::extradata(parameters),
    )
}

/// Reads the cues of a packet with a reader from [`demuxed_of`].
///
/// The function calls `each` for each cue, with its start, its end and its
/// texts. The times are in seconds. The end is `None` if it is not known.
pub fn demuxed_cues(
    demuxed: &Demuxed,
    packet: &Packet,
    at: Timeline,
    mut each: impl FnMut(f64, Option<f64>, Vec<Text>),
) {
    let (Some(pts), Some(data)) = (packet.pts(), packet.data()) else {
        return;
    };
    let start = pts as f64 * at.time_base;
    let end = (packet.duration() > 0).then(|| start + packet.duration() as f64 * at.time_base);
    let addition = ffmpeg_safe::block_addition(packet, matroska::ADDITION);
    demuxed.cues(
        data,
        addition,
        (start, end),
        at.time_base,
        |start, end, texts| each(start - at.offset, end.map(|end| end - at.offset), texts),
    );
}

/// The relation between the timestamps of a track and the time of the media.
#[derive(Clone, Copy, Debug)]
pub struct Timeline {
    /// The duration of one timestamp unit in seconds.
    pub time_base: f64,
    /// The time in the track at which the media starts, in seconds.
    pub offset: f64,
}

/// The time when a cue disappears.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum End {
    /// At this time, in seconds.
    At(f64),
    /// When the next cue of the track starts. Some formats work in this way.
    Next,
    /// The file does not contain the time.
    Unknown,
}

/// The content of a subtitle packet.
pub struct Shown {
    /// The time when the cue appears, in seconds.
    pub start: f64,
    /// The time when the cue disappears.
    pub end: End,
    /// The texts of the cue. It is empty if the packet contains only bitmaps,
    /// or if it clears the screen.
    pub texts: Vec<Text>,
    /// The decoded subtitle, which contains the bitmaps. It is empty for SAMI.
    pub decoded: Decoded,
}

/// Reads the packets of one subtitle track.
pub struct Words {
    /// Its text, read in the encoding its file was found in, or looks to
    /// be in, where it isn't UTF-8.
    text: SubtitleText,
    /// How an ASS or SSA track's lines are drawn.
    script: Option<Script>,
    /// How another track's lines start, as its header says.
    defaults: Defaults,
    /// Whether its cues are given as they show, each till the next.
    till_next: bool,
    /// Whether its file gives each line its length, so one of no length
    /// shows nothing (`ffmpeg_safe::has_durations`).
    lengths_given: bool,
    /// Whether it's SubRip, read as its packets have it, into `line`.
    srt: bool,
    /// Whether it's WebVTT, read as its packets have it: a stream's, as
    /// a file is read whole.
    webvtt: bool,
    /// Its SYNCs' reader, if it's SAMI, read as its packets have it, into
    /// `line`: its paragraphs of `class` alone, if it's given one.
    sami: Option<sami::Reader>,
    class: Option<String>,
    line: String,
}

impl Words {
    /// Creates a reader for a track of the codec `id`.
    ///
    /// `decoder` is the open decoder of the track. `encoding` is the `iconv`
    /// name of the text encoding. If it is `None`, the reader guesses the
    /// encoding of text that is not UTF-8. ASS and SSA tracks use the fonts in
    /// their script first, and then `fonts`. See [`Words::take_font_files`].
    pub fn of_track(
        id: codec::Id,
        decoder: &ffmpeg::decoder::Subtitle,
        encoding: Option<&str>,
        fonts: Option<Arc<Fonts>>,
    ) -> Self {
        let (script, defaults) = match header(decoder) {
            Some(header) if is_styled(id) => (
                Some(Script::parse(&header).with_fonts(fonts)),
                Defaults::default(),
            ),
            Some(header) => (None, Defaults::of(&header)),
            None => (None, Defaults::default()),
        };
        Self {
            text: SubtitleText::with_encoding(encoding),
            script,
            defaults,
            till_next: ffmpeg_safe::is_shown_until_next(id),
            srt: id == codec::Id::SUBRIP,
            webvtt: id == codec::Id::WEBVTT,
            sami: (id == codec::Id::SAMI).then(sami::Reader::default),
            ..Self::none()
        }
    }

    /// Creates a reader for a track without content.
    pub fn none() -> Self {
        Self {
            text: SubtitleText::with_encoding(None),
            script: None,
            defaults: Defaults::default(),
            till_next: false,
            lengths_given: false,
            srt: false,
            webvtt: false,
            sami: None,
            class: None,
            line: String::new(),
        }
    }

    /// Sets whether each line in the file has a duration. If it is `true`, a
    /// line without a duration is not shown.
    #[must_use]
    pub fn with_durations(mut self, given: bool) -> Self {
        self.lengths_given = given;
        self
    }

    /// Sets the class of the paragraphs to show from a SAMI file. The classes
    /// of SAMI are usually languages. `None` shows all paragraphs.
    #[must_use]
    pub fn with_class(mut self, class: Option<String>) -> Self {
        self.class = class;
        self
    }

    /// Adds the files of the fonts of the media file, which [`Fonts::new`]
    /// returned. A track that is not ASS or SSA does not keep them, because its
    /// text cannot use them.
    #[must_use]
    pub fn with_font_files(mut self, files: Vec<Vec<u8>>) -> Self {
        self.script = self.script.map(|script| script.with_font_files(files));
        self
    }

    /// Returns the files of the fonts that the text can use: the ones of the
    /// script, and the ones from [`Words::with_font_files`]. Give them to a
    /// [`FontLoader`](subtitles::FontLoader) before the text is drawn.
    ///
    /// Returns `None` for a track that is not ASS or SSA. The reader does not
    /// keep the files, so a second call returns none of them.
    pub fn take_font_files(&mut self) -> Option<Vec<Vec<u8>>> {
        self.script.as_mut().map(Script::take_font_files)
    }

    /// Decodes a packet and returns its content.
    ///
    /// `decoder` must be the decoder of the track. Returns `None` if the
    /// packet changes nothing on the screen, or if it cannot be decoded.
    pub fn read(
        &mut self,
        decoder: &mut ffmpeg::decoder::Subtitle,
        packet: &Packet,
        at: Timeline,
    ) -> Option<Shown> {
        if self.sami.is_some() {
            return self.sync(packet, at);
        }
        let mut decoded = Decoded::empty();
        match decoder.decode(packet, &mut decoded.0) {
            Ok(true) => {}
            Ok(false) => return None,
            Err(err) => {
                log::debug!("subtitle decode error: {err}");
                return None;
            }
        }
        let (start, end) = self.times(&decoded.0, packet, at)?;
        let texts = self.texts(&decoded.0, packet);
        Some(Shown {
            start,
            end,
            texts,
            decoded,
        })
    }

    /// A SAMI packet's cue, shown till the next of its class: FFmpeg's
    /// decoder joins every class's paragraphs, ends each SYNC at the next
    /// whatever its class, and turns away one any of which clears. None
    /// for a SYNC with nothing of its class.
    fn sync(&mut self, packet: &Packet, at: Timeline) -> Option<Shown> {
        let start = packet.pts()? as f64 * at.time_base - at.offset;
        let reader = self.sami.as_mut()?;
        self.line.clear();
        let source = self.text.packet(packet);
        let text = match reader.to_ass(&source, self.class.as_deref(), &mut self.line) {
            Synced::Passes => return None,
            Synced::Clears => None,
            Synced::Shows => ass::parse(&self.line, None),
        };
        Some(Shown {
            start,
            end: End::Next,
            texts: text.into_iter().collect(),
            decoded: Decoded::empty(),
        })
    }

    /// When a decoded `subtitle` of `packet` starts and ends; none for a
    /// line of no length, where its file gives each its length.
    fn times(
        &self,
        subtitle: &ffmpeg::Subtitle,
        packet: &Packet,
        at: Timeline,
    ) -> Option<(f64, End)> {
        let decoded = subtitle
            .pts()
            .map(|pts| pts as f64 / f64::from(ffmpeg::ffi::AV_TIME_BASE));
        let sent = packet.pts().map(|pts| pts as f64 * at.time_base);
        // Cues shown till the next are timed by their packets, as mpv times
        // them all: FFmpeg gives them the time the one before changed.
        let base = if self.till_next {
            sent.or(decoded)
        } else {
            decoded.or(sent)
        }? - at.offset;
        let start = base + f64::from(subtitle.start()) / 1000.0;
        let end = match subtitle.end() {
            u32::MAX if self.till_next => return Some((start, End::Next)),
            // A line of no length: FFmpeg gives one of any an end.
            0 if self.lengths_given => return None,
            0 | u32::MAX if packet.duration() > 0 => base + packet.duration() as f64 * at.time_base,
            0 | u32::MAX => return Some((start, End::Unknown)),
            end => base + f64::from(end) / 1000.0,
        };
        let end = if end > start {
            End::At(end)
        } else {
            End::Unknown
        };
        Some((start, end))
    }

    /// The words of each part of a decoded `subtitle` of `packet`, in the
    /// box a WebVTT cue's settings give it.
    fn texts(&mut self, subtitle: &ffmpeg::Subtitle, packet: &Packet) -> Vec<Text> {
        let mut texts = Vec::new();
        for rect in subtitle.rects() {
            texts.extend(match rect {
                Rect::Ass(_) if self.srt => {
                    self.line.clear();
                    let at = ffmpeg_safe::subtitle_position(packet);
                    srt::to_ass(&self.text.packet(packet), at, &mut self.line);
                    ass::parse(&self.line, None)
                }
                Rect::Ass(_) if self.webvtt => {
                    let id = ffmpeg_safe::cue_identifier(packet);
                    let source = self.text.packet(packet);
                    webvtt::parse(&source, &Sheet::default(), id.as_deref())
                }
                Rect::Ass(rect) => {
                    let event = self.text.ass(&rect);
                    ass::parse_event(&event, self.script.as_mut(), &self.defaults)
                }
                Rect::Text(text) => parse_plain(&self.text.plain(&text)),
                Rect::Bitmap(_) | Rect::None(_) => None,
            });
        }
        if let Some(cue_box) =
            ffmpeg_safe::cue_settings(packet).and_then(|settings| CueBox::parse(&settings))
        {
            for text in &mut texts {
                text.cue_box = Some(cue_box);
            }
        }
        texts
    }
}

/// Returns the width and the height of the canvas for the bitmaps, in pixels.
///
/// The canvas can change with each subtitle in PGS. Returns `None` if the
/// decoder does not know the size.
pub fn canvas(decoder: &ffmpeg::decoder::Subtitle) -> Option<(u32, u32)> {
    // SAFETY: the decoder's context is valid while it is. Read through
    // the pointer, never a reference: it holds the file's numbers, which
    // its Rust enums may have no variant for.
    let (width, height) = unsafe {
        let raw = decoder.as_ptr();
        ((*raw).width, (*raw).height)
    };
    (width > 0 && height > 0).then_some((width as u32, height as u32))
}

/// A text track's header: an ASS or SSA track's own, or the one FFmpeg
/// writes for another, whose default style holds what a track says of its
/// lines, as MicroDVD's default line.
fn header(decoder: &ffmpeg::decoder::Subtitle) -> Option<Cow<'_, str>> {
    // SAFETY: the decoder is open, and its header, where it has one, is
    // `subtitle_header_size` bytes it owns.
    unsafe {
        let context = decoder.as_ptr();
        let (data, size) = ((*context).subtitle_header, (*context).subtitle_header_size);
        match usize::try_from(size) {
            Ok(size) if !data.is_null() && size > 0 => {
                Some(String::from_utf8_lossy(slice::from_raw_parts(data, size)))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "tests/subtitles.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/subtitles_properties.rs"]
mod properties;
