//! Technical details of the streams that play, for the console.
//!
//! They are read from the decoders before the first frame is decoded.

use std::ffi::{CStr, c_char, c_int};

use ffmpeg::util::{color, format::Pixel, format::Sample};
use ffmpeg::{codec, ffi};
use ffmpeg_next as ffmpeg;
use serde::Serialize;

use ffmpeg_safe::{Colors, Layout};
use subtitles::{Matrix, YCbCr};

use super::probe::{DolbyVision, first_field};
use super::raw::Developed;

/// Details of the file or stream as a whole.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContainerDetails {
    /// The name of the container format, such as "QuickTime / MOV".
    pub format: String,
    /// The bit rate of all streams together, in bits per second, or `None` if
    /// it is not known.
    pub bit_rate: Option<u64>,
}

/// Details of the video stream that plays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoDetails {
    /// The profile of the codec, such as "High" or "Main 10", if it has one.
    pub profile: Option<String>,
    /// The width and height of the coded pictures in pixels, before any
    /// scaling.
    pub coded_size: (u32, u32),
    /// The pixel format in the notation of FFmpeg, such as "yuv420p10le", if
    /// it is known.
    pub pixel_format: Option<&'static str>,
    /// The Y'CbCr matrix in the notation of FFmpeg, or `None` if the stream
    /// gives none.
    pub matrix: Option<&'static str>,
    /// The color primaries in the notation of FFmpeg, or `None` if the stream
    /// gives none.
    pub primaries: Option<&'static str>,
    /// The transfer function in the notation of FFmpeg, or `None` if the
    /// stream gives none.
    pub transfer: Option<&'static str>,
    /// Whether the samples use the full range ("pc") and not the video range
    /// ("tv"). `None` if the stream does not say.
    pub full_range: Option<bool>,
    /// The matrix and range that Plays uses to decode the pictures, or `None`
    /// for RGB pictures.
    ///
    /// The colors of ASS subtitles are converted with it, so that they match
    /// the video.
    pub ycbcr: Option<YCbCr>,
    /// The bit rate in bits per second, or `None` if it is not known.
    pub bit_rate: Option<u64>,
    /// Whether the stream says that its pictures are interlaced. Deinterlaced,
    /// each of them becomes two frames.
    pub interlaced: bool,
    /// The Dolby Vision configuration of the stream, or `None` if it has none.
    ///
    /// Plays shows Dolby Vision as HDR, whatever `transfer` says. Profile 5,
    /// for example, gives no transfer function.
    pub dolby_vision: Option<DolbyVision>,
    /// The enhancement layer of Dolby Vision profile 7 that the pictures are
    /// combined with. `None` for other videos, and until the first picture is
    /// combined.
    ///
    /// If the layer has a track of its own, `dolby_vision` is `None`.
    pub enhancement: Option<Enhancement>,
    /// The format of the developed pictures of ProRes RAW, which stores sensor
    /// data. `None` for other codecs, and until the first picture is
    /// developed.
    pub developed: Option<Developed>,
}

/// The kind of an enhancement layer of Dolby Vision profile 7.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Enhancement {
    /// A minimal enhancement layer (MEL), which changes nothing in the picture.
    Minimal,
    /// A full enhancement layer (FEL), which changes the picture.
    Full,
}

/// Details of the audio stream that plays.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioDetails {
    /// The profile of the codec, if it has one.
    pub profile: Option<String>,
    /// The sample rate in Hz.
    pub sample_rate: u32,
    /// The number of channels.
    pub channels: u16,
    /// The channel layout, such as "5.1(side)", if it is known.
    pub layout: Option<String>,
    /// Whether one of several channels is the center channel at the front,
    /// where films have most of their dialogue.
    pub center: bool,
    /// The sample format in the notation of FFmpeg, such as "fltp", if it is
    /// known.
    pub sample_format: Option<&'static str>,
    /// The number of bits per sample. `None` for lossy codecs, which have no
    /// fixed number.
    pub bits: Option<u32>,
    /// The bit rate in bits per second, or `None` if it is not known.
    pub bit_rate: Option<u64>,
}

impl ContainerDetails {
    pub(super) fn of(input: &ffmpeg::format::context::Input) -> Self {
        Self {
            format: input.format().description().to_owned(),
            bit_rate: positive(input.bit_rate()),
        }
    }
}

impl VideoDetails {
    pub(super) fn of(decoder: &ffmpeg::decoder::Video) -> Self {
        let parameters = codec::Parameters::from(decoder);
        let colors = Colors::of_decoder(decoder);
        let full_range = match colors.range {
            color::Range::JPEG => Some(true),
            color::Range::MPEG => Some(false),
            color::Range::Unspecified => None,
        };
        Self {
            profile: profile(decoder),
            coded_size: (decoder.width(), decoder.height()),
            pixel_format: Some(decoder.format())
                .filter(|format| *format != Pixel::None)
                .and_then(Pixel::descriptor)
                .map(|descriptor| descriptor.name()),
            matrix: Some(colors.space)
                .filter(|space| *space != color::Space::Unspecified)
                .and_then(|space| space.name()),
            primaries: Some(colors.primaries)
                .filter(|primaries| *primaries != color::Primaries::Unspecified)
                .and_then(|primaries| primaries.name()),
            transfer: Some(colors.transfer)
                .filter(|transfer| *transfer != color::TransferCharacteristic::Unspecified)
                .and_then(|transfer| transfer.name()),
            full_range,
            ycbcr: ycbcr(decoder.format(), colors, decoder.height()),
            bit_rate: positive(decoder.bit_rate() as i64),
            interlaced: first_field(ffmpeg_safe::field_order(&parameters)).is_some(),
            dolby_vision: ffmpeg_safe::DolbyVision::of(&parameters).map(DolbyVision::of),
            enhancement: None,
            developed: None,
        }
    }

    /// Its pictures develop into `developed`, Y'CbCr as they're shown.
    pub(super) fn develop_into(&mut self, developed: Developed) {
        self.developed = Some(developed);
        self.ycbcr = Some(YCbCr {
            matrix: Matrix::Bt2020,
            full_range: false,
        });
    }

    /// Returns `true` if Plays shows the video as HDR.
    ///
    /// This is the case for PQ, HLG, Dolby Vision and developed ProRes RAW.
    pub fn hdr(&self) -> bool {
        self.dolby_vision.is_some()
            || self.enhancement.is_some()
            || self.developed.is_some()
            || matches!(self.transfer, Some("smpte2084" | "arib-std-b67"))
    }
}

impl AudioDetails {
    pub(super) fn of(decoder: &ffmpeg::decoder::Audio) -> Self {
        Self {
            profile: profile(decoder),
            sample_rate: decoder.rate(),
            channels: decoder.channels(),
            layout: layout(decoder),
            center: Layout::of_parameters(&codec::Parameters::from(decoder))
                .center()
                .is_some(),
            sample_format: Some(decoder.format())
                .filter(|format| *format != Sample::None)
                .map(|format| format.name()),
            bits: bits(decoder),
            bit_rate: positive(decoder.bit_rate() as i64),
        }
    }
}

/// The matrix a frame `height` tall is encoded with, its luma weights
/// (Kr, Kb) chosen as `decoder::set_colorspace` chooses swscale's.
pub(super) fn matrix(space: color::Space, height: u32) -> Matrix {
    match space {
        color::Space::BT709 => Matrix::Bt709,
        color::Space::FCC => Matrix::Fcc,
        color::Space::SMPTE240M => Matrix::Smpte240M,
        color::Space::BT2020NCL | color::Space::BT2020CL => Matrix::Bt2020,
        color::Space::Unspecified if height >= 720 => Matrix::Bt709,
        _ => Matrix::Bt601,
    }
}

/// How pictures in `format`, of `colors` and `height` tall, are encoded,
/// as `yuv` decodes them: their matrix, and the full range where they say
/// or their format is JPEG's; none for R'G'B'.
pub(super) fn ycbcr(format: Pixel, colors: Colors, height: u32) -> Option<YCbCr> {
    if ffmpeg_safe::is_rgb(format) || colors.space == color::Space::RGB {
        return None;
    }
    Some(YCbCr {
        matrix: matrix(colors.space, height),
        full_range: colors.range == color::Range::JPEG || format == Pixel::YUVJ420P,
    })
}

/// The bits a sample its decoder says it has, or its codec has if it has
/// a fixed number; lossy codecs have none.
fn bits(decoder: &ffmpeg::decoder::Audio) -> Option<u32> {
    // SAFETY: the context is open.
    unsafe {
        let context = decoder.as_ptr();
        sample_bits((*context).bits_per_raw_sample, (*context).codec_id)
    }
}

/// The bits a sample has, `raw` as a decoder or a stream says, or as
/// `codec` has if it has a fixed number.
pub(super) fn sample_bits(raw: c_int, codec: ffi::AVCodecID) -> Option<u32> {
    let bits = match raw {
        // SAFETY: looks the codec up in FFmpeg's table.
        0 => unsafe { ffi::av_get_bits_per_sample(codec) },
        raw => raw,
    };
    u32::try_from(bits).ok().filter(|bits| *bits > 0)
}

pub(super) fn positive(bit_rate: i64) -> Option<u64> {
    u64::try_from(bit_rate).ok().filter(|rate| *rate > 0)
}

/// The profile's name, for codecs that have them.
fn profile(decoder: &ffmpeg::codec::decoder::Opened) -> Option<String> {
    // SAFETY: the context is open.
    unsafe {
        let context = decoder.as_ptr();
        profile_name((*context).codec_id, (*context).profile)
    }
}

/// The name of `codec`'s profile `profile`, for codecs that have them,
/// such as "High" or "Main 10".
pub(super) fn profile_name(codec: ffi::AVCodecID, profile: c_int) -> Option<String> {
    // SAFETY: FFmpeg's names are static strings.
    unsafe { string(ffi::avcodec_profile_name(codec, profile)) }
}

/// The channel layout's name, such as "stereo".
fn layout(decoder: &ffmpeg::decoder::Audio) -> Option<String> {
    // SAFETY: the context is open.
    unsafe { layout_name(&(*decoder.as_ptr()).ch_layout) }
}

/// `layout`'s name, such as "stereo" or "5.1(side)".
pub(super) fn layout_name(layout: &ffi::AVChannelLayout) -> Option<String> {
    let mut name = [0 as c_char; 64];
    // SAFETY: the layout is borrowed; FFmpeg writes a terminated string of
    // at most the buffer's size.
    unsafe {
        if ffi::av_channel_layout_describe(layout, name.as_mut_ptr(), name.len()) < 0 {
            return None;
        }
        string(name.as_ptr())
    }
}

/// # Safety
/// `name` is null or a terminated string.
pub(super) unsafe fn string(name: *const c_char) -> Option<String> {
    if name.is_null() {
        return None;
    }
    // SAFETY: as the caller promises.
    let name = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    (!name.is_empty()).then(|| name.into_owned())
}

#[cfg(test)]
#[path = "tests/details.rs"]
mod tests;
