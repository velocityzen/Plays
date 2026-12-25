//! What a stream is, as FFmpeg has it: its codec as FFmpeg's table
//! describes it, whether it's subtitles or a font attached, how often its
//! frames come, its language, and its pixels' shape.

use std::ffi::{CStr, CString};

use ffmpeg_next::format::context::Input;
use ffmpeg_next::format::stream::Stream;
use ffmpeg_next::{DictionaryRef, Rational, codec, ffi, media};

use crate::{extradata, tag};

/// The media types of attachments taken as fonts, as mpv takes them.
const FONT_TYPES: [&str; 9] = [
    "application/x-truetype-font",
    "application/vnd.ms-opentype",
    "application/x-font-ttf",
    "application/x-font",
    "application/font-sfnt",
    "font/collection",
    "font/otf",
    "font/sfnt",
    "font/ttf",
];
/// How the names of attachments taken as fonts whatever their type end.
const FONT_ENDINGS: [&str; 4] = [".ttf", ".ttc", ".otf", ".otc"];

/// What FFmpeg's table of codecs says of one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Described {
    /// Its long name, such as "H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10".
    pub long_name: Option<String>,
    /// Subtitles as text rather than pictures.
    pub text: bool,
    /// Each frame stands alone, none made from another's (ProRes's).
    pub intra_only: bool,
}

impl Described {
    /// What the table says of `id`.
    pub fn of(id: codec::Id) -> Self {
        // SAFETY: FFmpeg's table lives as long as the program.
        unsafe { Self::of_descriptor(ffi::avcodec_descriptor_get(id.into())) }
    }

    /// What the table says of the codec FFmpeg names `name`, such as
    /// `subrip`; nothing of a name it has none by.
    pub fn named(name: &str) -> Self {
        let Ok(name) = CString::new(name) else {
            return Self::default();
        };
        // SAFETY: as above; the name is a terminated string.
        unsafe { Self::of_descriptor(ffi::avcodec_descriptor_get_by_name(name.as_ptr())) }
    }

    /// # Safety
    ///
    /// `descriptor` is null or one of FFmpeg's table's.
    unsafe fn of_descriptor(descriptor: *const ffi::AVCodecDescriptor) -> Self {
        if descriptor.is_null() {
            return Self::default();
        }
        // SAFETY: as the caller says; its long name is null or a terminated
        // string the table keeps.
        unsafe {
            let long_name = (*descriptor).long_name;
            Self {
                long_name: (!long_name.is_null())
                    .then(|| CStr::from_ptr(long_name).to_string_lossy().into_owned())
                    .filter(|name| !name.is_empty()),
                text: (*descriptor).props & ffi::AV_CODEC_PROP_TEXT_SUB != 0,
                intra_only: (*descriptor).props & ffi::AV_CODEC_PROP_INTRA_ONLY != 0,
            }
        }
    }
}

/// How often `stream`'s frames come: their average, else the rate FFmpeg
/// guesses, from 1 to 480 a second.
pub fn frame_rate(stream: &Stream) -> Option<Rational> {
    [stream.avg_frame_rate(), stream.rate()]
        .into_iter()
        .find(|rate| rate.numerator() > 0 && rate.denominator() > 0)
        .filter(|rate| (1.0..=480.0).contains(&f64::from(*rate)))
}

/// How many of `stream`'s pictures are decoded before one shown before
/// them, at most, as FFmpeg found: none where they're shown as they come.
pub fn reordered(stream: &Stream) -> usize {
    // SAFETY: a stream's parameters are there while its context is open.
    let delay = unsafe { (*(*stream.as_ptr()).codecpar).video_delay };
    usize::try_from(delay).unwrap_or_default()
}

/// A stream's language, as its tags say, unless they say it has none
/// (`zxx`) or it's unknown (`und`).
pub fn language(metadata: &DictionaryRef<'_>) -> Option<String> {
    tag(metadata, c"language").filter(|code| !matches!(code.as_str(), "und" | "zxx"))
}

/// The shape of `stream`'s pixels, width over height, where its container
/// gives one.
pub fn container_aspect(stream: &Stream) -> Option<Rational> {
    // SAFETY: the stream is valid while borrowed, and the field a plain pair
    // of numbers.
    shape(unsafe { (*stream.as_ptr()).sample_aspect_ratio })
}

/// The shape of the pixels `parameters`' pictures are coded with, where
/// they give one.
pub fn coded_aspect(parameters: &codec::Parameters) -> Option<Rational> {
    // SAFETY: as above, for the parameters.
    shape(unsafe { (*parameters.as_ptr()).sample_aspect_ratio })
}

/// The size `parameters`' pictures are coded at, where they give one.
pub fn coded_size(parameters: &codec::Parameters) -> Option<(u32, u32)> {
    // SAFETY: as above, for the parameters.
    let (width, height) = unsafe {
        let raw = parameters.as_ptr();
        ((*raw).width, (*raw).height)
    };
    let size = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// The code `parameters`' container gives their codec by (MP4's sample
/// entry's), as FFmpeg reads it: its first byte lowest.
pub fn codec_tag(parameters: &codec::Parameters) -> u32 {
    // SAFETY: as above, for the parameters.
    unsafe { (*parameters.as_ptr()).codec_tag }
}

/// Give the decoder `context` its codec by `tag`, as `codec_tag` reads
/// one, before it opens: where its container gave none (ProRes in MKV).
pub fn set_codec_tag(context: &mut codec::Context, tag: u32) {
    // SAFETY: the context is valid and borrowed mutably, the tag a number.
    unsafe { (*context.as_mut_ptr()).codec_tag = tag };
}

/// How many times fewer chroma samples than luma `parameters`' pictures
/// have across, as a power of two (1 for 4:2:2, 0 for 4:4:4), where their
/// pixel format is one FFmpeg has.
pub fn chroma_shift(parameters: &codec::Parameters) -> Option<u8> {
    // SAFETY: the format is read as the number it is, and made a pixel
    // format only where FFmpeg has one by that number, whose descriptor
    // is FFmpeg's own, kept as long as the program runs.
    unsafe {
        let format = (*parameters.as_ptr()).format;
        if !(0..ffi::AVPixelFormat::AV_PIX_FMT_NB as i32).contains(&format) {
            return None;
        }
        let format = std::mem::transmute::<i32, ffi::AVPixelFormat>(format);
        Some(ffi::av_pix_fmt_desc_get(format).as_ref()?.log2_chroma_w)
    }
}

/// Whether `parameters` are subtitles': FFmpeg's, or WebVTT's in MP4
/// (`wvtt`), which FFmpeg reads as data, their decoding left to its
/// caller.
pub fn is_subtitles(parameters: &codec::Parameters) -> bool {
    match parameters.medium() {
        media::Type::Subtitle => true,
        media::Type::Data => codec_tag(parameters) == u32::from_le_bytes(*b"wvtt"),
        _ => false,
    }
}

/// The fonts `input`'s attachments hold, as mpv takes them: those of a
/// font's media type, or named as fonts are.
pub fn attached_fonts(input: &Input) -> Vec<Vec<u8>> {
    input
        .streams()
        .filter(|stream| {
            let metadata = stream.metadata();
            let tag = |key| tag(&metadata, key);
            stream.parameters().medium() == media::Type::Attachment
                && (tag(c"mimetype").is_some_and(|kind| FONT_TYPES.contains(&kind.as_str()))
                    || tag(c"filename").is_some_and(|name| {
                        FONT_ENDINGS.iter().any(|ending| {
                            name.len() > ending.len()
                                && name
                                    .get(name.len() - ending.len()..)
                                    .is_some_and(|end| end.eq_ignore_ascii_case(ending))
                        })
                    }))
        })
        .map(|stream| extradata(&stream.parameters()).to_vec())
        .filter(|font| !font.is_empty())
        .collect()
}

/// `ratio`, where it's a shape: above nothing either way.
fn shape(ratio: ffi::AVRational) -> Option<Rational> {
    (ratio.num > 0 && ratio.den > 0).then(|| ratio.into())
}

#[cfg(test)]
#[path = "tests/stream.rs"]
mod tests;
