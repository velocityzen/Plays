//! A subtitle's text, a WebVTT cue's settings, and a decoder for them.
//! ffmpeg-next's `Ass::get` and `Text::get` take a rect's bytes for UTF-8
//! without looking, and read a rect without text from a null pointer; its
//! packets' side data is read as a Rust enum of the kinds it knows, which
//! a kind newer than it isn't. A track's text that isn't UTF-8 is read in
//! the encoding it looks to be in (`SubtitleText`).

use std::borrow::Cow;
use std::ffi::{CStr, c_char};

use chardetng::EncodingDetector;
use ffmpeg_next::codec::subtitle::{Ass, Text};
use ffmpeg_next::packet::Ref;
use ffmpeg_next::{Dictionary, Error, Packet, Rational, codec, decoder, ffi};

/// How many bytes of a track's lines that aren't UTF-8 their encoding is
/// told from.
const SAMPLE: usize = 16 * 1024;

/// An ASS rect's event line, where only what's ASCII in it is needed: the
/// style it names, its tags. Bytes that aren't UTF-8 are replaced.
pub fn ass_line<'a>(rect: &Ass<'a>) -> Cow<'a, str> {
    // SAFETY: the rect is the subtitle's, which outlives `'a`.
    String::from_utf8_lossy(unsafe { bytes((*rect.as_ptr()).ass) })
}

/// A subtitle track's text, read as UTF-8 where it is, and otherwise in
/// the encoding its lines that aren't look to be in so far, as a file's
/// is: a decoder not told an encoding gives its text as it is
/// (`subtitle_decoder`). Where a line has been UTF-8 beyond ASCII, bytes
/// that aren't are replaced.
#[derive(Default)]
pub struct SubtitleText {
    /// What its lines that aren't UTF-8 look like, and how many of their
    /// bytes it's seen; boxed, as most tracks are UTF-8.
    seen: Option<Box<(EncodingDetector, usize)>>,
    utf8: bool,
}

impl SubtitleText {
    /// An ASS rect's event line.
    pub fn ass<'a>(&mut self, rect: &Ass<'a>) -> Cow<'a, str> {
        // SAFETY: as in `ass_line`.
        self.read(unsafe { bytes((*rect.as_ptr()).ass) })
    }

    /// A plain text rect's text.
    pub fn plain<'a>(&mut self, rect: &Text<'a>) -> Cow<'a, str> {
        // SAFETY: as in `ass_line`.
        self.read(unsafe { bytes((*rect.as_ptr()).text) })
    }

    fn read<'a>(&mut self, bytes: &'a [u8]) -> Cow<'a, str> {
        match std::str::from_utf8(bytes) {
            Ok(text) => {
                self.utf8 |= !text.is_ascii();
                Cow::Borrowed(text)
            }
            Err(_) if self.utf8 => String::from_utf8_lossy(bytes),
            Err(_) => {
                let seen = self
                    .seen
                    .get_or_insert_with(|| Box::new((EncodingDetector::new(), 0)));
                let (detector, fed) = &mut **seen;
                if *fed < SAMPLE {
                    detector.feed(bytes, false);
                    detector.feed(b"\n", false);
                    *fed += bytes.len() + 1;
                }
                detector
                    .guess(None, false)
                    .decode_without_bom_handling(bytes)
                    .0
            }
        }
    }
}

/// The settings a WebVTT cue's `packet` carries beside its words, if it
/// has any. Bytes that aren't UTF-8 are replaced.
pub fn cue_settings(packet: &Packet) -> Option<Cow<'_, str>> {
    let mut size = 0;
    // SAFETY: the packet is FFmpeg's while it's borrowed; it gives a
    // pointer to its side data of the kind and how many bytes it holds, or
    // null.
    let data = unsafe {
        ffi::av_packet_get_side_data(
            packet.as_ptr(),
            ffi::AVPacketSideDataType::AV_PKT_DATA_WEBVTT_SETTINGS,
            &raw mut size,
        )
    };
    if data.is_null() {
        return None;
    }
    // SAFETY: `size` bytes at `data`, the packet's while it's borrowed.
    let bytes = unsafe { std::slice::from_raw_parts(data, size) };
    Some(String::from_utf8_lossy(bytes))
}

/// The bytes of the text at `text`, none if it's null.
///
/// # Safety
///
/// `text` is null, or a nul-terminated string that outlives `'a`.
unsafe fn bytes<'a>(text: *const c_char) -> &'a [u8] {
    if text.is_null() {
        return &[];
    }
    // SAFETY: the caller's.
    unsafe { CStr::from_ptr(text) }.to_bytes()
}

/// Whether `id`'s subtitles are given as they show, each open-ended, its
/// `end()` `u32::MAX`, until the next, and timed by their packets: CEA-608
/// captions, as mpv opens them. Otherwise FFmpeg gives a caption only once
/// the next replaces it, about a second late, at the time the one before
/// it changed.
pub fn shown_till_next(id: codec::Id) -> bool {
    id == codec::Id::EIA_608
}

/// Whether `id`'s bitmaps' canvas is fitted to the picture's height
/// without stretching, centred across, rather than stretched over it:
/// PGS's, as mpv fits them.
pub fn fitted_to_height(id: codec::Id) -> bool {
    id == codec::Id::HDMV_PGS_SUBTITLE
}

/// A decoder for a subtitle stream, converting its text from `encoding`
/// (an iconv name) where FFmpeg can, and giving it as it is where it
/// can't or isn't told one, for `SubtitleText` to read, rather than
/// dropping what isn't UTF-8. Those `shown_till_next` are given as they
/// show.
pub fn subtitle_decoder(
    parameters: &codec::Parameters,
    time_base: Rational,
    encoding: Option<&str>,
) -> Result<decoder::Subtitle, Error> {
    let open = |encoding: Option<&str>| {
        let context = codec::context::Context::from_parameters(parameters.clone())?;
        let mut decoder = context.decoder();
        // Lets FFmpeg take a cue's end from its packet's duration.
        decoder.set_packet_time_base(time_base);
        let codec = decoder::find(parameters.id()).ok_or(Error::DecoderNotFound)?;
        let mut options = Dictionary::new();
        match encoding {
            Some(encoding) => options.set("sub_charenc", encoding),
            None => options.set("sub_charenc_mode", "ignore"),
        }
        if shown_till_next(parameters.id()) {
            options.set("real_time", "1");
        }
        decoder.open_as_with(codec, options)?.subtitle()
    };
    match encoding {
        Some(encoding) => open(Some(encoding)).or_else(|err| {
            log::warn!("can't convert subtitles from {encoding}: {err}");
            open(None)
        }),
        None => open(None),
    }
}

#[cfg(test)]
#[path = "tests/subtitle.rs"]
mod tests;
