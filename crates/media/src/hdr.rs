//! HDR video on an SDR screen, converted on the CPU.
//!
//! This is for software decoding and for Linux. The pictures are in BT.2020 or
//! in the primaries that they name, such as P3, with the PQ transfer function
//! (as in HDR10) or HLG. The math and the tone
//! mapping of each row are in the `hdr` crate, which the stream server also
//! uses. Tone mapping fits the brightness of HDR into the range of the screen.
//! This module shares the rows of a picture between the CPU cores.
//!
//! On macOS, a Metal shader in gpui does the same on the GPU. Profiles 5 and
//! 20 of Dolby Vision need another step first, which is in
//! [`dovi`](crate::dovi).

use anyhow::{Result, ensure};
use ffmpeg::frame;
use ffmpeg_next as ffmpeg;

pub use ::hdr::{
    ColorFormat, Primaries, SceneCurve, ShotCurve, ToneCurve, ToneMapper, ToneMapping, Transfer,
    by_rows, decode, encode, peak_nits, sdr_to_hdr,
};

/// Exported for tests.
#[cfg(any(test, feature = "testing"))]
pub use ::hdr::{REFERENCE_WHITE_NITS, pq_to_nits};
/// Exported for the tests of Picture in Picture, on macOS.
#[cfg(all(target_os = "macos", any(test, feature = "testing")))]
pub use ::hdr::{
    hlg_nits_to_scene, hlg_scene_to_nits, hlg_to_scene, nits_to_pq, scene_to_hlg, srgb_decode,
    srgb_encode,
};

use super::dovi;
use super::picture::{Offered, bgra_rows};

/// Returns the HDR10+ curve for the scene of `frame`.
///
/// Returns `None` if the frame has none, or if `tone` ignores the curves of
/// the video.
pub fn scene_curve(frame: &frame::Video, tone: ToneMapping) -> Option<SceneCurve> {
    tone.own.then(|| SceneCurve::of(frame)).flatten()
}

/// Attaches the HDR10+ curve of its scene to a frame that was read back from
/// the GPU.
///
/// [`SceneCurve::of`] then finds the curve again.
///
/// # Errors
///
/// Returns an error if there is not enough memory.
pub fn attach_scene_curve(frame: &mut frame::Video, curve: &SceneCurve) -> Result<()> {
    ensure!(curve.attach(frame), "no memory for a frame's HDR10+");
    Ok(())
}

/// Returns the Dolby Vision curve for the shot of `frame`.
///
/// Returns `None` if the frame has none, or if `tone` ignores the curves of
/// the video.
pub fn shot_curve(frame: &frame::Video, tone: ToneMapping) -> Option<ShotCurve> {
    tone.own.then(|| ShotCurve::of(frame)).flatten()
}

/// Returns whether `frame` is SDR or HDR, and which tone mapping curves come
/// with it.
///
/// The curves of Dolby Vision come before those of HDR10+.
pub fn offered(frame: &frame::Video) -> Offered {
    if ShotCurve::of(frame).is_some() {
        Offered::DolbyVision
    } else if dovi::reshaping(frame).is_some() {
        // It's shown by its own metadata alone.
        Offered::Hdr
    } else if SceneCurve::of(frame).is_some() {
        Offered::Hdr10Plus
    } else if Transfer::of(frame).is_some() {
        Offered::Hdr
    } else {
        Offered::Sdr
    }
}

/// Attaches the Dolby Vision curve of its shot to a frame that was read back
/// from the GPU.
///
/// [`ShotCurve::of`] then finds the curve again.
///
/// # Errors
///
/// Returns an error if there is not enough memory.
pub fn attach_shot_curve(frame: &mut frame::Video, curve: &ShotCurve) -> Result<()> {
    ensure!(
        curve.attach(frame),
        "no memory for a frame's Dolby Vision RPU"
    );
    Ok(())
}

/// Attaches the peak brightness in nits to a frame that was read back from the
/// GPU.
///
/// The value is stored as the MaxCLL of the frame, where [`peak_nits`] finds
/// it again.
///
/// # Errors
///
/// Returns an error if there is not enough memory.
pub fn attach_peak(frame: &mut frame::Video, nits: f32) -> Result<()> {
    ensure!(
        ::hdr::attach_peak(frame, nits),
        "no memory for a frame's peak"
    );
    Ok(())
}

/// Converts an HDR picture to BGRA for an SDR screen.
///
/// `data` holds pixels in the format RGB48LE, with `stride` bytes per row. The
/// result has 4 bytes per pixel and no padding between rows. If Dolby Vision
/// metadata asks for it, the fine contrast of the shot is kept.
pub fn tone_mapped(
    mapper: &mut ToneMapper,
    data: &[u8],
    stride: usize,
    width: usize,
    height: usize,
) -> Vec<u8> {
    let row = |y: usize| &data[y * stride..][..width * 6];
    mapper.ready_detail(width, height, row);
    let mapper = &*mapper;
    bgra_rows(width, height, |y, out| mapper.row(y, row(y), out))
}

/// Converts an HDR picture with alpha to BGRA for an SDR screen, and keeps the
/// alpha.
///
/// `data` holds pixels in the format RGBA64LE, with `stride` bytes per row.
/// The result has 4 bytes per pixel and no padding between rows. Unlike
/// [`tone_mapped`], this does not handle fine contrast, because only Dolby
/// Vision has it, and Dolby Vision has no alpha.
pub fn tone_mapped_with_alpha(
    mapper: &ToneMapper,
    data: &[u8],
    stride: usize,
    width: usize,
    height: usize,
) -> Vec<u8> {
    bgra_rows(width, height, |y, out| {
        let (pixels, _) = data[y * stride..][..width * 8].as_chunks::<8>();
        let mut rgb48 = Vec::with_capacity(width * 6);
        for pixel in pixels {
            rgb48.extend_from_slice(&pixel[..6]);
        }
        mapper.row(y, &rgb48, out);
        let (out, _) = out.as_chunks_mut::<4>();
        for (out, pixel) in out.iter_mut().zip(pixels) {
            let alpha = u32::from(u16::from_le_bytes([pixel[6], pixel[7]]));
            out[3] = ((alpha * 255 + 32767) / 65535) as u8;
        }
    })
}

#[cfg(test)]
#[path = "tests/hdr.rs"]
mod tests;
