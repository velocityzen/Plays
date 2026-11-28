//! A subtitle's text, a WebVTT cue's settings, and a decoder for them.
//! ffmpeg-next's `Ass::get` and `Text::get` take a rect's bytes for UTF-8
//! without looking, and read a rect without text from a null pointer; its
//! packets' side data is read as a Rust enum of the kinds it knows, which
//! a kind newer than it isn't.

use std::borrow::Cow;
use std::ffi::{CStr, c_char};

use ffmpeg_next::codec::subtitle::{Ass, Text};
use ffmpeg_next::packet::Ref;
use ffmpeg_next::{Dictionary, Error, Packet, Rational, codec, decoder, ffi};

/// An ASS rect's event line. Bytes that aren't UTF-8 are replaced.
pub fn ass_line<'a>(rect: &Ass<'a>) -> Cow<'a, str> {
    // SAFETY: the rect is the subtitle's, which outlives `'a`.
    unsafe { read((*rect.as_ptr()).ass) }
}

/// A plain text rect's text. Bytes that aren't UTF-8 are replaced.
pub fn plain_text<'a>(rect: &Text<'a>) -> Cow<'a, str> {
    // SAFETY: as in `ass_line`.
    unsafe { read((*rect.as_ptr()).text) }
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

/// The text at `text`, none if it's null.
///
/// # Safety
///
/// `text` is null, or a nul-terminated string that outlives `'a`.
unsafe fn read<'a>(text: *const c_char) -> Cow<'a, str> {
    if text.is_null() {
        return Cow::Borrowed("");
    }
    // SAFETY: the caller's.
    String::from_utf8_lossy(unsafe { CStr::from_ptr(text) }.to_bytes())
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
/// (an iconv name) where FFmpeg can, and as it is where it can't. Those
/// `shown_till_next` are given as they show.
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
        if let Some(encoding) = encoding {
            options.set("sub_charenc", encoding);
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
