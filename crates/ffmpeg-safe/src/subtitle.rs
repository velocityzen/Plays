//! A subtitle's text, a WebVTT cue's settings, and a decoder for them.
//! ffmpeg-next's `Ass::get` and `Text::get` take a rect's bytes for UTF-8
//! without looking, and read a rect without text from a null pointer; its
//! packets' side data is read as a Rust enum of the kinds it knows, which
//! a kind newer than it isn't. A track's text that isn't UTF-8 is read in
//! the encoding its file was found in, or that it looks to be in
//! (`SubtitleText`).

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

/// An ASS rect's event line, where only what's ASCII in it is needed: the
/// style it names, its tags. Bytes that aren't UTF-8 are replaced.
pub fn ass_line<'a>(rect: &Ass<'a>) -> Cow<'a, str> {
    // SAFETY: the rect is the subtitle's, which outlives `'a`.
    String::from_utf8_lossy(unsafe { bytes((*rect.as_ptr()).ass) })
}

/// A subtitle track's text, read as UTF-8 where it is, and otherwise in
/// the encoding its file was found in, or that its lines that aren't
/// look to be in so far, as a file's is: a decoder not told an encoding
/// gives its text as it is (`subtitle_decoder`), and a packet's text is
/// as it's written. Where a line has been UTF-8 beyond ASCII, bytes that
/// aren't are replaced.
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
    /// A track whose file was found to be in `encoding`, an iconv name as
    /// `subtitle_decoder` takes, if it's one encoding_rs knows.
    pub fn told(encoding: Option<&str>) -> Self {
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

    /// The text `packet` carries, as it's written, without the nuls after
    /// it: SubRip's.
    pub fn packet<'a>(&mut self, packet: &'a Packet) -> Cow<'a, str> {
        let bytes = packet.data().unwrap_or_default();
        let end = bytes
            .iter()
            .rposition(|byte| *byte != 0)
            .map_or(0, |at| at + 1);
        self.read(&bytes[..end])
    }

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

    /// A whole file's text, read whole rather than by FFmpeg, in the
    /// encoding `encoding_of` finds it in, told the one its file was found
    /// in, without its byte order mark.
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

/// The encoding of `bytes`, a whole text or, not `whole`, its start, and
/// the length of the byte order mark it starts with: as its mark says;
/// else UTF-8 where it is, a start that ends partway through a character
/// too; else `otherwise`, if given; else the one it looks to be in.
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

/// The settings a WebVTT cue's `packet` carries beside its words, if it
/// has any. Bytes that aren't UTF-8 are replaced.
pub fn cue_settings(packet: &Packet) -> Option<Cow<'_, str>> {
    side_data(
        packet,
        ffi::AVPacketSideDataType::AV_PKT_DATA_WEBVTT_SETTINGS,
    )
    .map(String::from_utf8_lossy)
}

/// The identifier a WebVTT cue's `packet` carries beside its words, if it
/// has one. Bytes that aren't UTF-8 are replaced.
pub fn cue_identifier(packet: &Packet) -> Option<Cow<'_, str>> {
    side_data(
        packet,
        ffi::AVPacketSideDataType::AV_PKT_DATA_WEBVTT_IDENTIFIER,
    )
    .map(String::from_utf8_lossy)
}

/// A SubRip cue's `X1:`–`Y2:` coordinates, as its `packet` carries them:
/// left, top, right and bottom.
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

/// The addition of ID `id` a Matroska block's `packet` carries beside
/// it, if it carries one: FFmpeg keeps a block's last.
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

/// Whether a subtitle file of FFmpeg's format `format` gives each line of
/// its stream of `id` its length, so one of no length shows nothing: text
/// in any file but Matroska, whose block of no length shows till the
/// next. How long a bitmap shows is its decoder's to say.
pub fn lengths_given(format: &str, id: codec::Id) -> bool {
    crate::Described::of(id).text && !format.split(',').any(|name| name == "matroska")
}

/// A decoder for a subtitle stream, converting its text from `encoding`
/// (an iconv name) where FFmpeg can, and giving it as it is where it
/// can't or isn't told one, for `SubtitleText` to read, rather than
/// dropping what isn't UTF-8. Those `shown_till_next` are given as they
/// show. A DVD's subpictures are drawn in the palette of the IFO at
/// `palette`, where one's given, as a VOB holds none of its own.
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
        if shown_till_next(parameters.id()) {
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
