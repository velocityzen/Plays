//! Converts decoded frames to BGRA images for an SDR screen.
//!
//! The conversion corrects pixels that are not square, scales the picture
//! down, tone maps HDR, and applies the gamma setting.

use std::ffi::c_int;
use std::ptr;
use std::sync::Arc;

use anyhow::{Context as _, Result, anyhow, bail};
use ffmpeg::software::scaling;
use ffmpeg::util::{color, format::Pixel};
use ffmpeg::{Rational, frame};
use ffmpeg_next as ffmpeg;
use gpui::RenderImage;

use super::rational;
use crate::picture::{self, Look};
use crate::{dovi, hdr};
use ffmpeg_safe::Colors;

/// What a frame is converted to before it becomes BGRA.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Light {
    /// Straight to BGRA, by swscale.
    Sdr,
    /// 16-bit RGB, then tone mapped.
    Hdr(hdr::Transfer),
    /// 16-bit 4:4:4 planes, reshaped, then tone mapped.
    DolbyVision,
}

/// What a scaler is made for: frames of a format, size and colours, made
/// into `light`'s at `output`'s size. A frame of other ones needs another.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    format: Pixel,
    size: (u32, u32),
    colors: Colors,
    light: Light,
    output: (u32, u32),
}

pub(crate) struct Scaler {
    context: scaling::Context,
    key: Key,
    output: frame::Video,
    /// For HDR frames, Dolby Vision's included (always PQ).
    tone_mapper: Option<hdr::ToneMapper>,
}

/// Convert a decoded frame to a BGRA image gpui can draw, as `look` says.
pub(super) fn convert(
    scaler: &mut Option<Scaler>,
    max_short_side: Option<u32>,
    frame: &frame::Video,
    look: Look,
) -> Result<Arc<RenderImage>> {
    let (width, height, pixels) = convert_pixels(scaler, max_short_side, frame, look)?;
    // gpui reads image bytes as BGRA, which is exactly what we converted to.
    let buffer = image::RgbaImage::from_raw(width, height, pixels)
        .ok_or_else(|| anyhow!("frame buffer has the wrong size"))?;
    Ok(Arc::new(RenderImage::new(vec![image::Frame::new(buffer)])))
}

/// How swscale scales `frame` and converts it to `light`'s: bilinear, and
/// working out each pixel's chroma in full for BGRA of samples deeper than
/// 8 bits, which it otherwise makes a percent or two too dark.
fn scaling_flags(frame: &frame::Video, light: Light) -> scaling::Flags {
    if light == Light::Sdr && ffmpeg_safe::depth(frame).is_some_and(|depth| depth > 8) {
        scaling::Flags::BILINEAR | scaling::Flags::FULL_CHR_H_INT
    } else {
        scaling::Flags::BILINEAR
    }
}

/// Convert a decoded frame to tightly packed BGRA for an SDR screen, its
/// width and height and its pixels: corrected for non-square pixels,
/// scaled down to `max_short_side`, HDR tone mapped, bent by the gamma, both
/// as `look` says.
pub(crate) fn convert_pixels(
    scaler: &mut Option<Scaler>,
    max_short_side: Option<u32>,
    frame: &frame::Video,
    look: Look,
) -> Result<(u32, u32, Vec<u8>)> {
    let reshaping = dovi::reshaping(frame);
    let light = match (&reshaping, hdr::Transfer::of(frame)) {
        (Some(_), _) => Light::DolbyVision,
        (None, Some(transfer)) => Light::Hdr(transfer),
        (None, None) => Light::Sdr,
    };
    let key = Key {
        format: frame.format(),
        size: (frame.width(), frame.height()),
        colors: Colors::of_frame(frame),
        light,
        output: output_size(
            frame.width(),
            frame.height(),
            frame.aspect_ratio(),
            max_short_side,
        ),
    };
    let size = key.output;
    // The one made for frames like it, else a new one, which a frame it
    // can't be made for leaves the last in place of.
    let made = match scaler.take_if(|made| made.key == key) {
        Some(made) => made,
        None => Scaler::new(key, frame)?,
    };
    let Scaler {
        context,
        output,
        tone_mapper,
        ..
    } = scaler.insert(made);
    let pixels = match tone_mapper {
        Some(mapper) => tone_mapped(
            mapper,
            (context, output),
            frame,
            reshaping.as_ref(),
            size,
            look,
        )?,
        None => sdr_pixels(context, frame, size, look.gamma_of(false))?,
    };
    Ok((size.0, size.1, pixels))
}

impl Scaler {
    /// One for frames like `frame`, as `key` says: straight to BGRA for
    /// SDR, else to 16-bit samples to tone map.
    fn new(key: Key, frame: &frame::Video) -> Result<Self> {
        let (format, tone_mapper) = match key.light {
            Light::Sdr => (Pixel::BGRA, None),
            // Alpha, where it has it, comes through beside the light.
            Light::Hdr(transfer) if ffmpeg_safe::has_alpha(frame) => {
                (Pixel::RGBA64LE, Some(hdr::ToneMapper::new(transfer)))
            }
            Light::Hdr(transfer) => (Pixel::RGB48LE, Some(hdr::ToneMapper::new(transfer))),
            Light::DolbyVision => (
                Pixel::YUV444P16LE,
                Some(hdr::ToneMapper::new(hdr::Transfer::Pq)),
            ),
        };
        let (width, height) = key.output;
        let mut context = scaling::Context::get(
            key.format,
            frame.width(),
            frame.height(),
            format,
            width,
            height,
            scaling_flags(frame, key.light),
        )
        .context("creating the pixel converter")?;
        // Dolby Vision's samples aren't YCbCr: they are only scaled, never
        // converted.
        if key.light != Light::DolbyVision {
            set_colorspace(&mut context, frame);
        }
        Ok(Self {
            context,
            key,
            output: frame::Video::empty(),
            tone_mapper,
        })
    }
}

/// An SDR `frame` scaled with `context` straight into the picture's own
/// pixels, `width` x `height`, then bent by `gamma`.
fn sdr_pixels(
    context: &mut scaling::Context,
    frame: &frame::Video,
    (width, height): (u32, u32),
    gamma: f32,
) -> Result<Vec<u8>> {
    let mut pixels = scale_to_bgra(context, frame, width, height)?;
    if gamma != 1.0 {
        let table = picture::gamma_table(gamma);
        picture::in_rows(&mut pixels, width as usize * 4, |_, row| {
            for pixel in row.as_chunks_mut::<4>().0 {
                let [b, g, r, a] = *pixel;
                *pixel = [table[b as usize], table[g as usize], table[r as usize], a];
            }
        });
    }
    Ok(pixels)
}

/// An HDR `frame` scaled with `context` into `output`'s 16-bit samples,
/// `width` x `height`, and tone mapped with `mapper` to BGRA, as `look`
/// says: reshaped first where it's Dolby Vision, as `reshaping` says.
fn tone_mapped(
    mapper: &mut hdr::ToneMapper,
    (context, output): (&mut scaling::Context, &mut frame::Video),
    frame: &frame::Video,
    reshaping: Option<&dovi::Reshaping>,
    (width, height): (u32, u32),
    look: Look,
) -> Result<Vec<u8>> {
    mapper.set_gamma(look.gamma_of(true));
    mapper.set_primaries(hdr::Primaries::of(frame));
    mapper.set_peak(match reshaping {
        Some(reshaping) => reshaping.peak_nits(),
        None => hdr::peak_nits(frame),
    });
    let curve = reshaping
        .is_none()
        .then(|| hdr::scene_curve(frame, look.tone));
    mapper.set_curve(curve.flatten().as_ref());
    mapper.set_shot_curve(hdr::shot_curve(frame, look.tone).as_ref());
    mapper.set_tone_curve(look.tone.curve);
    context.run(frame, output)?;
    let plane = |index| ffmpeg_safe::plane(output, index).context("a scaled plane is missing");
    Ok(match reshaping {
        Some(reshaping) => dovi::render(
            reshaping,
            mapper,
            [plane(0)?, plane(1)?, plane(2)?],
            width as usize,
            height as usize,
        ),
        None => {
            let (data, stride) = plane(0)?;
            let (width, height) = (width as usize, height as usize);
            if output.format() == Pixel::RGBA64LE {
                hdr::tone_mapped_with_alpha(mapper, data, stride, width, height)
            } else {
                hdr::tone_mapped(mapper, data, stride, width, height)
            }
        }
    })
}

/// Scale `frame` with `context`, made for its format and size, into
/// `width` x `height` tightly packed BGRA, with no frame in between.
fn scale_to_bgra(
    context: &mut scaling::Context,
    frame: &frame::Video,
    width: u32,
    height: u32,
) -> Result<Vec<u8>> {
    let stride = width as usize * 4;
    let len = stride * height as usize;
    let mut pixels = Vec::<u8>::with_capacity(len);
    let planes = [
        pixels.as_mut_ptr(),
        ptr::null_mut(),
        ptr::null_mut(),
        ptr::null_mut(),
    ];
    let strides = [c_int::try_from(stride)?, 0, 0, 0];
    // SAFETY: the context reads `frame`'s planes, as long as their strides
    // say, for the format and size it was made for, which its key holds
    // `frame` to; and writes `height` rows of `stride` bytes into the one
    // plane of packed BGRA it was made for, which `pixels` has room for.
    let made = unsafe {
        ffmpeg::ffi::sws_scale(
            context.as_mut_ptr(),
            (*frame.as_ptr()).data.as_ptr() as *const *const u8,
            (*frame.as_ptr()).linesize.as_ptr(),
            0,
            frame.height() as c_int,
            planes.as_ptr(),
            strides.as_ptr(),
        )
    };
    if made != height as c_int {
        bail!("the pixel converter made {made} rows of {height}");
    }
    // SAFETY: each of those rows is `stride` bytes, every pixel written:
    // all of `len`.
    unsafe { pixels.set_len(len) };
    Ok(pixels)
}

/// How many times wider or narrower than square a pixel is taken to be at
/// most: past any anamorphic lens's, so a file can't stretch a frame to
/// hundreds of megabytes.
const MAX_PIXEL_SHAPE: f64 = 16.0;

/// Pixels a frame is stretched to at most: DCI 8K's.
const MAX_PIXELS: f64 = 8192.0 * 4320.0;

/// Returns the width and height that a frame is converted to.
///
/// `sar` is the aspect ratio of a pixel, which the result corrects.
/// `max_short_side` limits the shorter side in pixels. Both sides of the
/// result are even. The result has no more pixels than the frame itself or
/// than 8K video, whichever is larger. A file with an extreme pixel shape can
/// therefore not use too much memory.
pub fn output_size(
    width: u32,
    height: u32,
    sar: Rational,
    max_short_side: Option<u32>,
) -> (u32, u32) {
    let sar = rational(sar).map_or(1.0, |sar| sar.clamp(1.0 / MAX_PIXEL_SHAPE, MAX_PIXEL_SHAPE));
    let mut w = f64::from(width) * sar;
    let mut h = f64::from(height);
    if let Some(max) = max_short_side {
        let short = w.min(h);
        if short > f64::from(max) {
            let scale = f64::from(max) / short;
            w *= scale;
            h *= scale;
        }
    }
    let most = (f64::from(width) * f64::from(height)).max(MAX_PIXELS);
    if w * h > most {
        let scale = (most / (w * h)).sqrt();
        w *= scale;
        h *= scale;
    }
    let even = |v: f64| ((v.round() as u32) & !1).max(2);
    (even(w), even(h))
}

/// Gives `frame`'s pixels the shape `aspect`, where its container gives
/// one.
pub(crate) fn set_aspect(frame: &mut frame::Video, aspect: Option<Rational>) {
    if let Some(aspect) = aspect {
        // SAFETY: the frame is valid and borrowed mutably, and the field a
        // plain pair of numbers.
        unsafe { (*frame.as_mut_ptr()).sample_aspect_ratio = aspect.into() };
    }
}

/// Fill in what `frame`'s color tags leave unspecified with what its
/// file's say (`file`). A ProRes frame's header always tags its colors,
/// unspecified or not, and FFmpeg takes them over its file's: an MKV's
/// HDR10, say, said there alone. A Y'CbCr picture tagged R'G'B' (a ProRes
/// header's 0, which FFmpeg reads as GBR) says nothing of its matrix.
pub(crate) fn set_colors(frame: &mut frame::Video, file: Colors) {
    let mut own = Colors::of_frame(frame);
    if own.space == color::Space::RGB && !ffmpeg_safe::is_rgb(frame.format()) {
        own.space = color::Space::Unspecified;
    }
    let colors = own.or(file);
    frame.set_color_range(colors.range);
    frame.set_color_space(colors.space);
    frame.set_color_primaries(colors.primaries);
    frame.set_color_transfer_characteristic(colors.transfer);
}

/// Use the right YUV matrix and range so colors match other players.
pub(crate) fn set_colorspace(context: &mut scaling::Context, frame: &frame::Video) {
    use ffmpeg::ffi;
    let colors = Colors::of_frame(frame);
    let matrix = match colors.space {
        color::Space::BT709 => ffi::SWS_CS_ITU709,
        color::Space::FCC => ffi::SWS_CS_FCC,
        color::Space::SMPTE240M => ffi::SWS_CS_SMPTE240M,
        color::Space::BT2020NCL | color::Space::BT2020CL => ffi::SWS_CS_BT2020,
        color::Space::Unspecified if frame.height() >= 720 => ffi::SWS_CS_ITU709,
        _ => ffi::SWS_CS_DEFAULT,
    };
    let full_range = matches!(colors.range, color::Range::JPEG) as c_int;
    // SAFETY: the context pointer is valid for the lifetime of `context`, and
    // sws_getCoefficients returns pointers to static tables.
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
#[path = "tests/convert.rs"]
mod tests;
