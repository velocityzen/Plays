//! The text and the settings of subtitles, and a decoder for them.
//!
//! `ffmpeg-next` reads the text of a subtitle as UTF-8 without a check, and
//! reads from a null pointer if there is no text. It also reads the kind of
//! side data as an enum, although a newer FFmpeg can have more kinds. This
//! module does not have these problems. It also finds the encoding of text
//! that is not UTF-8.

use std::borrow::Cow;
use std::ffi::{CStr, c_char};
use std::path::Path;

use chardetng::EncodingDetector;
use encoding_rs::Encoding;
use ffmpeg_next::codec::subtitle::{Ass, Text};
use ffmpeg_next::packet::Ref;
use ffmpeg_next::{Dictionary, Error, Packet, Rational, codec, decoder, ffi};

/// How many bytes of a track's lines that aren't UTF-8 their encoding is
/// told from.
const SAMPLE: usize = 16 * 1024;

/// Returns the event line of an ASS subtitle.
///
/// Bytes that are not UTF-8 are replaced. Use this function if you need only
/// the ASCII parts of the line, such as the style name and the tags. For the
/// text, use [`SubtitleText::ass`].
pub fn ass_line<'a>(rect: &Ass<'a>) -> Cow<'a, str> {
    // SAFETY: the rect is the subtitle's, which outlives `'a`.
    String::from_utf8_lossy(unsafe { bytes((*rect.as_ptr()).ass) })
}

/// Converts the text of one subtitle track to UTF-8.
///
/// Text that is valid UTF-8 does not change. Any other text is converted in
/// one of these ways:
///
/// 1. If the encoding of the file is known, the text is read in that encoding.
/// 2. If the track already contained UTF-8 text with characters outside ASCII,
///    the invalid bytes are replaced.
/// 3. Otherwise, the encoding is guessed from the invalid lines of the track
///    so far.
///
/// Use one value for each track, because the guess improves with each line.
#[derive(Default)]
pub struct SubtitleText {
    /// What its lines that aren't UTF-8 look like, and how many of their
    /// bytes it's seen; boxed, as most tracks are UTF-8.
    seen: Option<Box<(EncodingDetector, usize)>>,
    utf8: bool,
    /// The encoding its file was found in.
    told: Option<&'static Encoding>,
}

impl SubtitleText {
    /// Creates a converter for a track in a file with a known encoding.
    ///
    /// `encoding` is an `iconv` name, as in [`subtitle_decoder`]. If it is
    /// `None` or not a known name, the converter guesses the encoding.
    pub fn with_encoding(encoding: Option<&str>) -> Self {
        Self {
            told: encoding.and_then(|name| {
                if name.eq_ignore_ascii_case("MACCYRILLIC") {
                    Some(encoding_rs::X_MAC_CYRILLIC)
                } else {
                    Encoding::for_label(name.as_bytes())
                }
            }),
            ..Self::default()
        }
    }

    /// Returns the text of a packet, without the zero bytes at its end. Use it
    /// for formats whose packets contain plain text, such as SubRip.
    pub fn packet<'a>(&mut self, packet: &'a Packet) -> Cow<'a, str> {
        let bytes = packet.data().unwrap_or_default();
        let end = bytes
            .iter()
            .rposition(|byte| *byte != 0)
            .map_or(0, |at| at + 1);
        self.read(&bytes[..end])
    }

    /// Returns the event line of an ASS subtitle.
    pub fn ass<'a>(&mut self, rect: &Ass<'a>) -> Cow<'a, str> {
        // SAFETY: as in `ass_line`.
        self.read(unsafe { bytes((*rect.as_ptr()).ass) })
    }

    /// Returns the text of a plain text subtitle.
    pub fn plain<'a>(&mut self, rect: &Text<'a>) -> Cow<'a, str> {
        // SAFETY: as in `ass_line`.
        self.read(unsafe { bytes((*rect.as_ptr()).text) })
    }

    /// Returns the text of a complete subtitle file, without its byte order
    /// mark.
    ///
    /// The encoding comes from [`encoding_of`]. The lines that this converter
    /// has already read have no effect on it.
    pub fn file<'a>(&self, bytes: &'a [u8]) -> Cow<'a, str> {
        let (encoding, mark) = encoding_of(bytes, true, self.told);
        encoding.decode_without_bom_handling(&bytes[mark..]).0
    }

    fn read<'a>(&mut self, bytes: &'a [u8]) -> Cow<'a, str> {
        match std::str::from_utf8(bytes) {
            Ok(text) => {
                self.utf8 |= !text.is_ascii();
                Cow::Borrowed(text)
            }
            Err(_) if let Some(told) = self.told => told.decode_without_bom_handling(bytes).0,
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

/// Finds the encoding of a text, and returns it with the length of the byte
/// order mark in bytes.
///
/// `whole` is whether `bytes` is the complete text. If it is `false`, the text
/// can end inside a character. The first of these rules that applies gives the
/// encoding:
///
/// 1. The byte order mark at the start of the text.
/// 2. UTF-8, if the text is valid UTF-8.
/// 3. The encoding `otherwise`, if there is one.
/// 4. A guess from the bytes.
pub fn encoding_of(
    bytes: &[u8],
    whole: bool,
    otherwise: Option<&'static Encoding>,
) -> (&'static Encoding, usize) {
    if let Some(marked) = Encoding::for_bom(bytes) {
        return marked;
    }
    match std::str::from_utf8(bytes) {
        Ok(_) => return (encoding_rs::UTF_8, 0),
        Err(err) if !whole && err.error_len().is_none() => return (encoding_rs::UTF_8, 0),
        Err(_) => {}
    }
    let encoding = otherwise.unwrap_or_else(|| {
        let mut detector = EncodingDetector::new();
        detector.feed(bytes, true);
        detector.guess(None, false)
    });
    (encoding, 0)
}

/// Returns the settings of a WebVTT cue, such as its position.
///
/// The settings are side data of the packet. Bytes that are not UTF-8 are
/// replaced. Returns `None` if the cue has no settings.
pub fn cue_settings(packet: &Packet) -> Option<Cow<'_, str>> {
    side_data(
        packet,
        ffi::AVPacketSideDataType::AV_PKT_DATA_WEBVTT_SETTINGS,
    )
    .map(String::from_utf8_lossy)
}

/// Returns the identifier of a WebVTT cue.
///
/// The identifier is side data of the packet. Bytes that are not UTF-8 are
/// replaced. Returns `None` if the cue has no identifier.
pub fn cue_identifier(packet: &Packet) -> Option<Cow<'_, str>> {
    side_data(
        packet,
        ffi::AVPacketSideDataType::AV_PKT_DATA_WEBVTT_IDENTIFIER,
    )
    .map(String::from_utf8_lossy)
}

/// Returns the position of a SubRip cue: left, top, right and bottom.
///
/// These are the coordinates `X1`, `Y1`, `X2` and `Y2` of the file. Returns
/// `None` if the cue has no position.
pub fn subtitle_position(packet: &Packet) -> Option<[i32; 4]> {
    let bytes = side_data(
        packet,
        ffi::AVPacketSideDataType::AV_PKT_DATA_SUBTITLE_POSITION,
    )?;
    let words: &[u8; 16] = bytes.try_into().ok()?;
    Some(std::array::from_fn(|at| {
        i32::from_le_bytes([0, 1, 2, 3].map(|byte| words[at * 4 + byte]))
    }))
}

/// Returns the additional data of a Matroska block (`BlockAdditional`) that
/// has the id `id`.
///
/// FFmpeg keeps only the last addition of a block. Returns `None` if the block
/// has no addition, or if that addition has a different id.
pub fn block_addition(packet: &Packet, id: u64) -> Option<&[u8]> {
    let bytes = side_data(
        packet,
        ffi::AVPacketSideDataType::AV_PKT_DATA_MATROSKA_BLOCKADDITIONAL,
    )?;
    // Its ID first, in 8 bytes.
    let (own, addition) = bytes.split_first_chunk::<8>()?;
    (u64::from_be_bytes(*own) == id).then_some(addition)
}

/// The side data of `kind` that `packet` carries, if it has some.
fn side_data(packet: &Packet, kind: ffi::AVPacketSideDataType) -> Option<&[u8]> {
    let mut size = 0;
    // SAFETY: the packet is FFmpeg's while it's borrowed; it gives a
    // pointer to its side data of the kind and how many bytes it holds, or
    // null.
    let data = unsafe { ffi::av_packet_get_side_data(packet.as_ptr(), kind, &raw mut size) };
    if data.is_null() {
        return None;
    }
    // SAFETY: `size` bytes at `data`, the packet's while it's borrowed.
    Some(unsafe { std::slice::from_raw_parts(data, size) })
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

/// Returns `true` if subtitles of this codec stay on the screen until the next
/// one replaces them.
///
/// This is the case for CEA-608 captions. [`subtitle_decoder`] returns them
/// immediately, with the end time `u32::MAX`. Their start time is the time of
/// the packet. Without this mode, FFmpeg returns a caption only when the next
/// one replaces it, which is about one second too late.
pub fn is_shown_until_next(id: codec::Id) -> bool {
    id == codec::Id::EIA_608
}

/// Returns `true` if subtitle pictures of this codec keep their shape when
/// they are scaled to the video.
///
/// This is the case for PGS, the format of Blu-ray discs. Its canvas is scaled
/// to the height of the video and centered horizontally. The canvas of other
/// formats is stretched over the whole video.
pub fn fitted_to_height(id: codec::Id) -> bool {
    id == codec::Id::HDMV_PGS_SUBTITLE
}

/// Returns `true` if every line of a text subtitle stream has a duration, so
/// that a line without one is not shown.
///
/// `format` is the name of the container format in FFmpeg, and `id` is the
/// codec of the stream. The result is `true` for text in all formats except
/// Matroska, where a line without a duration stays until the next line. It is
/// `false` for pictures, because their decoder gives the duration.
pub fn has_durations(format: &str, id: codec::Id) -> bool {
    crate::CodecDescription::of(id).text && !format.split(',').any(|name| name == "matroska")
}

/// Opens a decoder for a subtitle stream.
///
/// - `time_base` is the unit of the packet times.
/// - `encoding` is the `iconv` name of the text encoding. FFmpeg converts the
///   text from it. If it is `None`, or if FFmpeg cannot convert from it, the
///   decoder returns the bytes unchanged. Read them with [`SubtitleText`].
/// - `palette` is the path of the IFO file with the colors of DVD subtitles,
///   because a VOB file does not contain them. It has no effect on other
///   codecs.
///
/// If [`is_shown_until_next`] returns `true` for the codec, the decoder returns
/// each subtitle as soon as it appears.
///
/// # Errors
///
/// Returns an error if FFmpeg has no decoder for the codec, or cannot open it.
pub fn subtitle_decoder(
    parameters: &codec::Parameters,
    time_base: Rational,
    encoding: Option<&str>,
    palette: Option<&Path>,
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
        if is_shown_until_next(parameters.id()) {
            options.set("real_time", "1");
        }
        if parameters.id() == codec::Id::DVD_SUBTITLE
            && let Some(ifo) = palette.and_then(Path::to_str)
        {
            options.set("ifo_palette", ifo);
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
