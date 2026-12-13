//! HDR video, PQ (HDR10) and HLG pictures in BT.2020, fitted to an SDR
//! screen on the CPU, for software decoding and Linux: the light's maths
//! and each row's tone mapping are the `hdr` crate's, which the stream
//! server shares; the rows are shared out among the CPU's cores here.
//! gpui's Metal shader for HDR surfaces (`surface_hdr_fragment` in
//! vendor/gpui) does the same on the GPU, under the screen's EDR headroom. Dolby Vision's
//! profiles 5 and 20 need more before they are HDR like the rest (`dovi`).

use anyhow::{Result, ensure};
use ffmpeg::{ffi, frame};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::sys;

pub use ::hdr::{
    SceneCurve, ShotCurve, ToneCurve, ToneMapper, ToneMapping, Transfer, encode, peak_nits,
    sdr_to_hdr,
};

/// For the tests.
#[cfg(test)]
pub use ::hdr::{REFERENCE_WHITE_NITS, pq_to_nits};
/// For the tests of Picture in Picture's frames, only on macOS.
#[cfg(all(target_os = "macos", test))]
pub use ::hdr::{
    hlg_nits_to_scene, hlg_scene_to_nits, hlg_to_scene, nits_to_pq, scene_to_hlg, srgb_decode,
    srgb_encode,
};

use super::picture::{self, bgra_rows};

/// HDR10+'s curve for `frame`'s scene, if it gives one and HDR is tone
/// mapped by Auto, the file's dynamic curves (`picture::tone_mapping`).
pub fn scene_curve(frame: &frame::Video) -> Option<SceneCurve> {
    picture::tone_mapping()
        .own
        .then(|| SceneCurve::of(frame))
        .flatten()
}

/// `curve` as gpui takes it, to fit to the screen as it draws.
pub fn gpui_curve(curve: &SceneCurve) -> gpui::SceneCurve {
    gpui::SceneCurve {
        target_nits: curve.target,
        peak_nits: curve.peak,
        knee: curve.knee,
        anchors: curve.anchors,
        anchor_count: curve.count,
    }
}

/// Give a frame read back from the GPU HDR10+'s curve for its scene, for
/// `SceneCurve::of` to find again.
pub fn attach_scene_curve(frame: &mut frame::Video, curve: &SceneCurve) -> Result<()> {
    ensure!(curve.attach(frame), "no memory for a frame's HDR10+");
    Ok(())
}

/// Dolby Vision's curve for `frame`'s shot, if its RPU gives one and HDR
/// is tone mapped by Auto, the file's dynamic curves (`picture::tone_mapping`).
pub fn shot_curve(frame: &frame::Video) -> Option<ShotCurve> {
    picture::tone_mapping()
        .own
        .then(|| ShotCurve::of(frame))
        .flatten()
}

/// What `frame` is, as `picture::offer` tells its block: SDR, or HDR, and
/// which of the file's dynamic curves it comes with: Dolby Vision's, else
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

// gpui fits a shot's curve as the `hdr` crate does, with as many trims,
// and Plays' curves as many floats.
const _: () = assert!(
    ::hdr::MOST_TRIMS == gpui::SHOT_CURVE_TRIMS
        && ::hdr::SHOT_PARAMS == gpui::SHOT_CURVE_PARAMS
        && ::hdr::GRADED_WHITE_NITS == gpui::GRADED_WHITE_NITS
        && ::hdr::TONE_PARAMS == gpui::TONE_CURVE_PARAMS
);

/// `curve` as gpui takes it.
pub fn gpui_tone_curve(curve: ToneCurve) -> gpui::ToneCurve {
    match curve {
        ToneCurve::Bt2390 => gpui::ToneCurve::Bt2390,
        ToneCurve::DolbyStatic => gpui::ToneCurve::DolbyStatic,
        ToneCurve::DolbyStatic203 => gpui::ToneCurve::DolbyStatic203,
        ToneCurve::Reinhard => gpui::ToneCurve::Reinhard,
    }
}

/// `curve` as gpui takes it, to fit to the screen as it draws.
pub fn gpui_shot_curve(curve: &ShotCurve) -> gpui::ShotCurve {
    let mut trims = [[0.0; 6]; gpui::SHOT_CURVE_TRIMS];
    for (into, trim) in trims.iter_mut().zip(curve.trims()) {
        *into = trim.values();
    }
    gpui::ShotCurve {
        shot: curve.signals(),
        mastered: curve.mastered_signal(),
        trims,
        trim_count: curve.trims().len(),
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
    // SAFETY: the side data FFmpeg makes for the frame is as big as asked,
    // and this kind is `ContentLightLevel`.
    unsafe {
        let side = ffi::av_frame_new_side_data(
            frame.as_mut_ptr(),
            ffi::AVFrameSideDataType::AV_FRAME_DATA_CONTENT_LIGHT_LEVEL,
            size_of::<sys::ContentLightLevel>(),
        );
        ensure!(
            !side.is_null() && !(*side).data.is_null(),
            "no memory for a frame's peak"
        );
        (*side)
            .data
            .cast::<sys::ContentLightLevel>()
            .write(sys::ContentLightLevel {
                max_cll: nits.round() as u32,
                max_fall: 0,
            });
    }
    Ok(())
}

/// Convert a `width` x `height` RGB48LE picture, `stride` bytes a row,
/// into tightly packed BGRA, its rows shared out among the CPU's cores.
pub fn tone_mapped(
    mapper: &ToneMapper,
    data: &[u8],
    stride: usize,
    width: usize,
    height: usize,
) -> Vec<u8> {
    bgra_rows(width, height, |y, out| {
        mapper.row(&data[y * stride..][..width * 6], out);
    })
}

/// Convert a `width` x `height` RGBA64LE picture, `stride` bytes a row,
/// into tightly packed BGRA as `tone_mapped` does, its alpha kept.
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
        mapper.row(&rgb48, out);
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

#[cfg(test)]
#[path = "tests/hdr_properties.rs"]
mod properties;
