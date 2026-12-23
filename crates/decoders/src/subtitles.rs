//! A subtitle track's packets read into the texts of the `subtitles`
//! crate: by the player, which draws them, and by the stream server, which
//! writes them for a cast or draws them into its video.
//!
//! FFmpeg turns every text format (ASS, MicroDVD) into ASS dialogue
//! lines; an ASS or SSA track's header is its script, and the header it
//! writes for another sets out how its lines start, as a MicroDVD
//! track's default style has them. SubRip, WebVTT and SAMI are read as
//! they're written, their markup by the `subtitles` crate, as FFmpeg
//! strips some of SubRip's, drops WebVTT's classes and joins SAMI's
//! languages; WebVTT's settings, which place its box, are left beside its
//! words. WebVTT in MP4 and Matroska and TTML in MP4, which FFmpeg demuxes
//! but has no decoder for, and MP4 timed text, whose decoder reads only
//! some of it, are read by the crate from their packets
//! (`subtitles::demuxed`).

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

/// A decoded `AVSubtitle`, freed when dropped.
pub struct Decoded(pub ffmpeg::Subtitle);

impl Decoded {
    /// With nothing in it yet.
    pub fn empty() -> Self {
        Self(ffmpeg::Subtitle::new())
    }

    /// Its bitmaps, each with which of its rects it is.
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

/// Whether a track of format `id` has a script that styles its lines.
pub fn is_styled(id: codec::Id) -> bool {
    matches!(id, codec::Id::ASS | codec::Id::SSA)
}

/// The subtitles of `parameters`, where FFmpeg demuxes them but can't
/// decode them: read by the `subtitles` crate.
pub fn demuxed_of(parameters: &codec::Parameters) -> Option<Demuxed> {
    Demuxed::of(
        parameters.id().name(),
        ffmpeg_safe::codec_tag(parameters),
        ffmpeg_safe::extradata(parameters),
    )
}

/// The cues `packet` of a track FFmpeg can't decode gives, to `each`: when
/// one starts, when it ends, if that's known, and its texts, timed as `at`
/// says.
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

/// How a track's timestamps are read: `time_base` seconds apart, from
/// `offset`, in seconds, where its media's timeline starts in them.
#[derive(Clone, Copy, Debug)]
pub struct Timeline {
    pub time_base: f64,
    pub offset: f64,
}

/// When a cue stops showing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum End {
    At(f64),
    /// As the next of its track starts: how the format gives its cues.
    Next,
    /// Its file doesn't say.
    Unknown,
}

/// What a packet shows: its texts, none where it clears what showed, or
/// has bitmaps alone, which `decoded` has.
pub struct Shown {
    pub start: f64,
    pub end: End,
    pub texts: Vec<Text>,
    pub decoded: Decoded,
}

/// How a track's words are read.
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
    /// shows nothing (`ffmpeg_safe::lengths_given`).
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
    /// A track of format `id`, decoded by `decoder`, its file found to be
    /// in `encoding` (an iconv name); told none, it's read in the encoding
    /// it looks to be in. An ASS or SSA track's lines are drawn with the
    /// fonts its script brings, then `fonts`.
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
            text: SubtitleText::told(encoding),
            script,
            defaults,
            till_next: ffmpeg_safe::shown_till_next(id),
            srt: id == codec::Id::SUBRIP,
            webvtt: id == codec::Id::WEBVTT,
            sami: (id == codec::Id::SAMI).then(sami::Reader::default),
            ..Self::none()
        }
    }

    /// Of a track with nothing to read.
    pub fn none() -> Self {
        Self {
            text: SubtitleText::told(None),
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

    /// As they are, each line of their file `given` its length, or not, so
    /// one of no length shows nothing where it is.
    #[must_use]
    pub fn lengths_given(mut self, given: bool) -> Self {
        self.lengths_given = given;
        self
    }

    /// Showing a SAMI file's paragraphs of `class` alone, if it's given
    /// one, rather than all of them.
    #[must_use]
    pub fn showing(mut self, class: Option<String>) -> Self {
        self.class = class;
        self
    }

    /// What `packet` shows, decoded by `decoder`, timed as `at` says; none
    /// if nothing changes.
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
            ffmpeg_safe::cue_settings(packet).and_then(|settings| CueBox::of(&settings))
        {
            for text in &mut texts {
                text.cue_box = Some(cue_box);
            }
        }
        texts
    }
}

/// The size `decoder` says the bitmaps it decodes are placed on, if it
/// does: a PGS track's is each display set's.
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
