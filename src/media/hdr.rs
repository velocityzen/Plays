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

pub use ::hdr::{ToneMapper, Transfer, encode, peak_nits, sdr_to_hdr};

/// For Picture in Picture's gamma (`ui::pip::gamma`), and the tests.
#[cfg(any(target_os = "macos", test))]
pub use ::hdr::{REFERENCE_WHITE_NITS, pq_to_nits};
/// For Picture in Picture's gamma and reshaping, only on macOS.
#[cfg(target_os = "macos")]
pub use ::hdr::{
    Tables, hlg_nits_to_scene, hlg_scene_to_nits, hlg_to_scene, nits_to_pq, scene_to_hlg,
    srgb_decode, srgb_encode,
};

use super::picture::bgra_rows;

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

#[cfg(test)]
#[path = "tests/hdr.rs"]
mod tests;
