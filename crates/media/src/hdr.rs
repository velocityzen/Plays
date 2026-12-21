//! HDR video, PQ (HDR10) and HLG pictures in BT.2020, fitted to an SDR
//! screen on the CPU, for software decoding and Linux: the light's maths
//! and each row's tone mapping are the `hdr` crate's, which the stream
//! server shares; the rows are shared out among the CPU's cores here.
//! gpui's Metal shader for HDR surfaces (`surface_hdr_fragment` in
//! vendor/gpui) does the same on the GPU, under the screen's EDR headroom. Dolby Vision's
//! profiles 5 and 20 need more before they are HDR like the rest (`dovi`).

use anyhow::{Result, ensure};
use ffmpeg::frame;
use ffmpeg_next as ffmpeg;

pub use ::hdr::{
    SceneCurve, ShotCurve, ToneCurve, ToneMapper, ToneMapping, Transfer, encode, peak_nits,
    sdr_to_hdr,
};

/// For the tests.
#[cfg(any(test, feature = "testing"))]
pub use ::hdr::{REFERENCE_WHITE_NITS, pq_to_nits};
/// For the tests of Picture in Picture's frames, only on macOS.
#[cfg(all(target_os = "macos", any(test, feature = "testing")))]
pub use ::hdr::{
    hlg_nits_to_scene, hlg_scene_to_nits, hlg_to_scene, nits_to_pq, scene_to_hlg, srgb_decode,
    srgb_encode,
};

use super::picture::{self, bgra_rows};

/// HDR10+'s curve for `frame`'s scene, if it gives one and HDR is tone
/// mapped by its video's own curves (`picture::tone_mapping`).
pub fn scene_curve(frame: &frame::Video) -> Option<SceneCurve> {
    picture::tone_mapping()
        .own
        .then(|| SceneCurve::of(frame))
        .flatten()
}

/// Give a frame read back from the GPU HDR10+'s curve for its scene, for
/// `SceneCurve::of` to find again.
pub fn attach_scene_curve(frame: &mut frame::Video, curve: &SceneCurve) -> Result<()> {
    ensure!(curve.attach(frame), "no memory for a frame's HDR10+");
    Ok(())
}

/// Dolby Vision's curve for `frame`'s shot, if its RPU gives one and HDR
/// is tone mapped by its video's own curves (`picture::tone_mapping`).
pub fn shot_curve(frame: &frame::Video) -> Option<ShotCurve> {
    picture::tone_mapping()
        .own
        .then(|| ShotCurve::of(frame))
        .flatten()
}

/// What `frame` is, as `picture::offer` tells its block: SDR, or HDR, and
/// which of its video's own curves it comes with: Dolby Vision's, else
/// HDR10+'s.
pub fn offered(frame: &frame::Video, dolby_vision: bool) -> picture::Offered {
    use picture::Offered;
    if ShotCurve::of(frame).is_some() {
        Offered::DolbyVision
    } else if !dolby_vision && SceneCurve::of(frame).is_some() {
        Offered::Hdr10Plus
    } else if dolby_vision || Transfer::of(frame).is_some() {
        Offered::Hdr
    } else {
        Offered::Sdr
    }
}

/// Give a frame read back from the GPU Dolby Vision's curve for its shot,
/// for `ShotCurve::of` to find again.
pub fn attach_shot_curve(frame: &mut frame::Video, curve: &ShotCurve) -> Result<()> {
    ensure!(
        curve.attach(frame),
        "no memory for a frame's Dolby Vision RPU"
    );
    Ok(())
}

/// Give a frame read back from the GPU the peak its video showed with, as
/// its MaxCLL, for `peak_nits` to find again.
pub fn attach_peak(frame: &mut frame::Video, nits: f32) -> Result<()> {
    ensure!(
        ::hdr::attach_peak(frame, nits),
        "no memory for a frame's peak"
    );
    Ok(())
}

/// Convert a `width` x `height` RGB48LE picture, `stride` bytes a row,
/// into tightly packed BGRA, its rows shared out among the CPU's cores,
/// with its shot's tone detail worked out first.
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

/// Convert a `width` x `height` RGBA64LE picture, `stride` bytes a row,
/// into tightly packed BGRA as `tone_mapped` does, its alpha kept, with no
/// tone detail: only Dolby Vision has it, which has no alpha.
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
