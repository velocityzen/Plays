//! A decoded frame made a picture to show: fitted within the largest it
//! shows, its pixels made square, and as tightly packed BGRA for an SDR
//! screen. HDR is tone mapped as Plays maps it, and Dolby Vision's IPT
//! (profile 5) reshaped first; profile 8 shows as the HDR10 or HLG it
//! carries, as Plays shows it.

use std::ffi::c_int;

use ffmpeg_next::format::Pixel;
use ffmpeg_next::software::scaling;
use ffmpeg_next::{Rational, color, ffi, frame};
use ffmpeg_safe::Colors;

/// The largest picture it makes: 720p's, which fills its window's right
/// column, and which it converts as fast as a frame comes.
pub const LARGEST: (u32, u32) = (1280, 720);

/// How many times wider or narrower than square a pixel is taken to be at
/// most.
const MOST_PIXEL_SHAPE: f64 = 16.0;

/// How a frame's light is fitted to SDR.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Light {
    Sdr,
    Hdr(hdr::Transfer),
    DolbyVision,
}

impl Light {
    /// As the window says it.
    pub fn said(self) -> &'static str {
        match self {
            Self::Sdr => "SDR",
            Self::Hdr(hdr::Transfer::Pq) => "HDR10, fitted to SDR",
            Self::Hdr(hdr::Transfer::Hlg) => "HLG, fitted to SDR",
            Self::DolbyVision => "Dolby Vision, fitted to SDR",
        }
    }
}

/// What a converter is made for: frames alike in all of it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Key {
    format: Pixel,
    size: (u32, u32),
    space: color::Space,
    range: color::Range,
    light: Light,
    output: (u32, u32),
}

struct Converter {
    key: Key,
    context: scaling::Context,
    output: frame::Video,
    mapper: Option<hdr::ToneMapper>,
}

/// Makes pictures of frames, with a converter made for the last.
#[derive(Default)]
pub struct Pictures {
    converter: Option<Converter>,
}

/// A frame made a picture: its size, and its BGRA.
pub struct Made {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    pub light: Light,
}

impl Pictures {
    pub fn make(&mut self, frame: &frame::Video) -> Result<Made, String> {
        // FFmpeg's converter aborts on a format it has no description of.
        if frame.format() == Pixel::None || frame.width() == 0 || frame.height() == 0 {
            return Err("a frame with no picture".to_owned());
        }
        let reshaping = reshaping(frame);
        let light = match (&reshaping, hdr::Transfer::of(frame)) {
            (Some(_), _) => Light::DolbyVision,
            (None, Some(transfer)) => Light::Hdr(transfer),
            (None, None) => Light::Sdr,
        };
        let colors = Colors::of_frame(frame);
        let key = Key {
            format: frame.format(),
            size: (frame.width(), frame.height()),
            space: colors.space,
            range: colors.range,
            light,
            output: fitted(frame.width(), frame.height(), frame.aspect_ratio()),
        };
        let converter = match self.converter.take_if(|made| made.key == key) {
            Some(converter) => converter,
            None => Converter::new(key, scaling_flags(light))?,
        };
        let Converter {
            context,
            output,
            mapper,
            ..
        } = self.converter.insert(converter);
        context
            .run(frame, output)
            .map_err(|err| format!("converting a frame: {err}"))?;
        let (width, height) = (key.output.0 as usize, key.output.1 as usize);
        let plane = |index| {
            ffmpeg_safe::plane(output, index)
                .ok_or_else(|| "a converted plane is missing".to_owned())
        };
        let mut bgra = vec![0; width * height * 4];
        match (mapper, &reshaping) {
            (Some(mapper), Some(reshaping)) => {
                mapper.set_peak(reshaping.peak_nits());
                mapper.set_curve(None);
                mapper.set_shot_curve(hdr::ShotCurve::of(frame).as_ref());
                let planes = [plane(0)?, plane(1)?, plane(2)?];
                let rows = |y: usize| planes.map(|(data, stride)| &data[y * stride..][..width * 2]);
                mapper.ready_reshaped_detail(reshaping, width, height, rows);
                for (y, out) in bgra.chunks_exact_mut(width * 4).enumerate() {
                    mapper.reshaped_row(reshaping, y, rows(y), out);
                }
            }
            (Some(mapper), None) => {
                mapper.set_peak(hdr::peak_nits(frame));
                mapper.set_curve(hdr::SceneCurve::of(frame).as_ref());
                mapper.set_shot_curve(hdr::ShotCurve::of(frame).as_ref());
                let (data, stride) = plane(0)?;
                let row = |y: usize| &data[y * stride..][..width * 6];
                mapper.ready_detail(width, height, row);
                for (y, out) in bgra.chunks_exact_mut(width * 4).enumerate() {
                    mapper.row(y, row(y), out);
                }
            }
            (None, _) => {
                let (data, stride) = plane(0)?;
                for (y, out) in bgra.chunks_exact_mut(width * 4).enumerate() {
                    out.copy_from_slice(&data[y * stride..][..width * 4]);
                }
            }
        }
        Ok(Made {
            width: key.output.0,
            height: key.output.1,
            bgra,
            light,
        })
    }
}

impl Converter {
    /// One for frames as `key` says, scaled with `flags`: straight to BGRA
    /// for SDR, else to 16-bit samples to tone map.
    fn new(key: Key, flags: scaling::Flags) -> Result<Self, String> {
        let (format, mapper) = match key.light {
            Light::Sdr => (Pixel::BGRA, None),
            Light::Hdr(transfer) => (Pixel::RGB48LE, Some(hdr::ToneMapper::new(transfer))),
            Light::DolbyVision => (
                Pixel::YUV444P16LE,
                Some(hdr::ToneMapper::new(hdr::Transfer::Pq)),
            ),
        };
        let mut context = scaling::Context::get(
            key.format,
            key.size.0,
            key.size.1,
            format,
            key.output.0,
            key.output.1,
            flags,
        )
        .map_err(|err| format!("a converter for {:?}: {err}", key.format))?;
        // Dolby Vision's samples aren't YCbCr: they're only scaled.
        if key.light != Light::DolbyVision {
            set_colorspace(&mut context, key);
        }
        Ok(Self {
            key,
            context,
            output: frame::Video::empty(),
            mapper,
        })
    }
}

/// How a converter scales and converts to `light`'s: bilinear, working out
/// each pixel's chroma in full for SDR's BGRA, which samples deeper than 8
/// bits otherwise make a percent or two too dark. Not for 16-bit samples:
/// at a frame's own size, swscale gets their colors wrong that way.
fn scaling_flags(light: Light) -> scaling::Flags {
    match light {
        Light::Sdr => scaling::Flags::BILINEAR | scaling::Flags::FULL_CHR_H_INT,
        Light::Hdr(_) | Light::DolbyVision => scaling::Flags::BILINEAR,
    }
}

/// The reshaping of a Dolby Vision frame shown as Plays shows it: IPT
/// alone, profile 5's. Profile 8's base layer is HDR10 or HLG, shown so.
fn reshaping(frame: &frame::Video) -> Option<hdr::Reshaping> {
    if Colors::of_frame(frame).space != color::Space::IPT_C2 && hdr::Transfer::of(frame).is_some() {
        return None;
    }
    hdr::Reshaping::of(frame)
}

/// The size to make a picture of a `width` x `height` frame whose pixels
/// are `aspect` wide: square pixels, within `LARGEST`, no larger than it
/// was decoded, both sides even.
pub fn fitted(width: u32, height: u32, aspect: Rational) -> (u32, u32) {
    let aspect = match (aspect.numerator(), aspect.denominator()) {
        (numerator, denominator) if numerator > 0 && denominator > 0 => (f64::from(numerator)
            / f64::from(denominator))
        .clamp(1.0 / MOST_PIXEL_SHAPE, MOST_PIXEL_SHAPE),
        _ => 1.0,
    };
    let wide = f64::from(width) * aspect;
    let high = f64::from(height);
    let scale = (f64::from(LARGEST.0) / wide)
        .min(f64::from(LARGEST.1) / high)
        .min(1.0);
    let even = |side: f64| ((side.round() as u32) & !1).max(2);
    (even(wide * scale), even(high * scale))
}

/// Convert with the matrix and range `key`'s frames say, as Plays does.
fn set_colorspace(context: &mut scaling::Context, key: Key) {
    let matrix = match key.space {
        color::Space::BT709 => ffi::SWS_CS_ITU709,
        color::Space::FCC => ffi::SWS_CS_FCC,
        color::Space::SMPTE240M => ffi::SWS_CS_SMPTE240M,
        color::Space::BT2020NCL | color::Space::BT2020CL => ffi::SWS_CS_BT2020,
        color::Space::Unspecified if key.size.1 >= 720 => ffi::SWS_CS_ITU709,
        _ => ffi::SWS_CS_DEFAULT,
    };
    let full_range = c_int::from(key.range == color::Range::JPEG);
    // SAFETY: the context is valid while borrowed, and sws_getCoefficients
    // gives pointers to static tables.
    unsafe {
        ffi::sws_setColorspaceDetails(
            context.as_mut_ptr(),
            ffi::sws_getCoefficients(matrix),
            full_range,
            ffi::sws_getCoefficients(ffi::SWS_CS_DEFAULT),
            1,
            0,
            1 << 16,
            1 << 16,
        );
    }
}

#[cfg(test)]
#[path = "tests/picture.rs"]
mod tests;
