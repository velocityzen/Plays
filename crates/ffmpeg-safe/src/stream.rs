//! The properties of a stream and its codec: the type, the frame rate, the
//! language, and the size and shape of the picture.

use std::ffi::{CStr, CString};

use ffmpeg_next::format::context::Input;
use ffmpeg_next::format::stream::{Disposition, Stream};
use ffmpeg_next::{DictionaryRef, Rational, codec, ffi, media};

use crate::{extradata, tag, tags};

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

/// What a muxer needs to know about a stream, to write its packets in another
/// file.
///
/// It is a copy, so it stays valid when the input is closed.
#[derive(Clone)]
pub struct StreamSetup {
    /// The index of the stream in its input.
    pub index: usize,
    /// How the stream is coded.
    pub parameters: codec::Parameters,
    /// The length of a tick of its timestamps, in seconds.
    pub time_base: Rational,
    /// The frames per second, if the input knows it.
    pub frame_rate: Option<Rational>,
    /// The width of a pixel divided by its height, if the input or the codec
    /// gives it.
    pub pixels: Option<Rational>,
    /// What the stream is for, such as the default stream, or a cover.
    pub disposition: Disposition,
    /// The tags, such as the language and the title.
    pub tags: Vec<(String, String)>,
}

// SAFETY: the parameters are a copy that nothing else has. A shared reference
// to them only lets FFmpeg read them.
unsafe impl Sync for StreamSetup {}

impl StreamSetup {
    /// Copies the setup of `stream`.
    pub fn of(stream: &Stream<'_>) -> Self {
        let parameters = stream.parameters().clone();
        Self {
            index: stream.index(),
            time_base: stream.time_base(),
            frame_rate: frame_rate(stream),
            pixels: container_aspect(stream).or_else(|| coded_aspect(&parameters)),
            disposition: stream.disposition(),
            tags: tags(&stream.metadata()),
            parameters,
        }
    }
}

/// The properties of a codec from the codec table of FFmpeg.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodecDescription {
    /// The long name, such as "H.264 / AVC / MPEG-4 AVC / MPEG-4 part 10".
    pub long_name: Option<String>,
    /// Whether this is a subtitle codec that stores text, and not pictures.
    pub text: bool,
    /// Whether each frame can be decoded without other frames, as in ProRes.
    pub intra_only: bool,
}

impl CodecDescription {
    /// Returns the properties of the codec with the id `id`. They have default
    /// values if FFmpeg does not know the codec.
    pub fn of(id: codec::Id) -> Self {
        // SAFETY: FFmpeg's table lives as long as the program.
        unsafe { Self::of_descriptor(ffi::avcodec_descriptor_get(id.into())) }
    }

    /// Returns the properties of the codec that FFmpeg calls `name`, such as
    /// `subrip`. They have default values if FFmpeg does not know the name.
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

/// Returns the frame rate of a video stream, in frames per second.
///
/// This is the average rate, or the rate that FFmpeg estimates if there is no
/// average. Returns `None` if there is no rate, or if the rate is not between
/// 1 and 480.
pub fn frame_rate(stream: &Stream) -> Option<Rational> {
    [stream.avg_frame_rate(), stream.rate()]
        .into_iter()
        .find(|rate| rate.numerator() > 0 && rate.denominator() > 0)
        .filter(|rate| (1.0..=480.0).contains(&f64::from(*rate)))
}

/// Returns the maximum number of pictures that are decoded before a picture
/// but shown after it.
///
/// The value is 0 if the pictures are shown in the order in which they are
/// decoded.
pub fn reordered(parameters: &codec::Parameters) -> usize {
    // SAFETY: the parameters are borrowed, and this is one of their plain
    // numbers.
    let delay = unsafe { (*parameters.as_ptr()).video_delay };
    usize::try_from(delay).unwrap_or_default()
}

/// Returns the language code from the metadata of a stream.
///
/// Returns `None` if there is no code, or if the code means an unknown
/// language (`und`) or no language (`zxx`).
pub fn language(metadata: &DictionaryRef<'_>) -> Option<String> {
    tag(metadata, c"language").filter(|code| !matches!(code.as_str(), "und" | "zxx"))
}

/// Returns the shape of a pixel (width divided by height) from the container
/// of a stream.
///
/// Returns `None` if the container does not specify it.
pub fn container_aspect(stream: &Stream) -> Option<Rational> {
    // SAFETY: the stream is valid while borrowed, and the field a plain pair
    // of numbers.
    shape(unsafe { (*stream.as_ptr()).sample_aspect_ratio })
}

/// Returns the shape of a pixel (width divided by height) from the codec
/// parameters of a stream.
///
/// Returns `None` if the parameters do not specify it.
pub fn coded_aspect(parameters: &codec::Parameters) -> Option<Rational> {
    // SAFETY: as above, for the parameters.
    shape(unsafe { (*parameters.as_ptr()).sample_aspect_ratio })
}

/// Returns the width and the height of the coded pictures in pixels.
///
/// Returns `None` if the parameters do not specify the size.
pub fn coded_size(parameters: &codec::Parameters) -> Option<(u32, u32)> {
    // SAFETY: as above, for the parameters.
    let (width, height) = unsafe {
        let raw = parameters.as_ptr();
        ((*raw).width, (*raw).height)
    };
    let size = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
    (size.0 > 0 && size.1 > 0).then_some(size)
}

/// Returns the order of the fields of a video stream, as a number of
/// `AVFieldOrder`. The value is 0 if the parameters do not specify it.
pub fn field_order(parameters: &codec::Parameters) -> u32 {
    // SAFETY: as above, for the parameters. The order is read as the number
    // it is, because a new FFmpeg can have orders that Rust does not know.
    unsafe {
        (&raw const (*parameters.as_ptr()).field_order)
            .cast::<u32>()
            .read()
    }
}

/// Returns the code that the container uses for the codec, such as the type of
/// the sample entry in MP4.
///
/// The code has four characters. The first character is the lowest byte. The
/// value is 0 if the container has no code.
pub fn codec_tag(parameters: &codec::Parameters) -> u32 {
    // SAFETY: as above, for the parameters.
    unsafe { (*parameters.as_ptr()).codec_tag }
}

/// Sets the codec tag of a decoder, in the form that [`codec_tag`] returns.
///
/// Call this before you open the decoder. It is necessary if the container has
/// no tag but the decoder needs one, as for ProRes in Matroska.
pub fn set_codec_tag(context: &mut codec::Context, tag: u32) {
    // SAFETY: the context is valid and borrowed mutably, the tag a number.
    unsafe { (*context.as_mut_ptr()).codec_tag = tag };
}

/// Returns the horizontal chroma subsampling as a power of two.
///
/// The value is 1 for 4:2:2 and 4:2:0, where chroma has half the width of
/// luma, and 0 for 4:4:4. Returns `None` if FFmpeg does not know the pixel
/// format.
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

/// Returns `true` if a stream contains subtitles.
///
/// This includes WebVTT in MP4 (`wvtt`). FFmpeg reports it as data and does
/// not decode it, so the caller must decode it.
pub fn is_subtitles(parameters: &codec::Parameters) -> bool {
    match parameters.medium() {
        media::Type::Subtitle => true,
        media::Type::Data => codec_tag(parameters) == u32::from_le_bytes(*b"wvtt"),
        _ => false,
    }
}

/// Returns the content of each font file that is attached to `input`.
///
/// An attachment is a font if it has the media type or the file name extension
/// of a font. Empty attachments are skipped.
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
