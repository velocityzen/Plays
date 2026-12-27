//! Dolby Vision video that has no HDR10 base layer.
//!
//! This is profile 5, which streaming services use, and profile 20, which is
//! stereo video in MV-HEVC. FFmpeg decodes only the first view of profile 20.
//! The pictures use the IPT color encoding of Dolby. They look right only
//! after a reshaping, which follows metadata (the RPU) that comes with each
//! frame.
//!
//! [`Reshaping`] from the `hdr` crate does this step. The result is linear
//! light in BT.2020, which is then handled like other HDR video.
//!
//! This module is the CPU version, for software decoding and for Linux. It
//! shares the rows of a picture between the CPU cores. On macOS, a Metal
//! shader in gpui does the same on the GPU.

use ffmpeg::frame;
use ffmpeg::util::color;
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::Colors;

pub use ::hdr::Reshaping;

use super::hdr::{ToneMapper, Transfer};
use super::picture::bgra_rows;

/// Returns the reshaping that a frame needs, or `None` if the frame can be
/// shown as it is.
///
/// A frame needs it if it is Dolby Vision with IPT pictures. Such pictures
/// have no color tags (profile 5), or are tagged as IPT-C2 (profile 20). Other
/// profiles, such as profile 8, contain an HDR10 or HLG picture.
pub fn reshaping(frame: &frame::Video) -> Option<Reshaping> {
    if Colors::of_frame(frame).space != color::Space::IPT_C2 && Transfer::of(frame).is_some() {
        return None;
    }
    Reshaping::of(frame)
}

/// Converts a Dolby Vision picture to BGRA for an SDR screen.
///
/// `planes` holds the three 16-bit planes of the picture, each with the length
/// of its rows in bytes. All planes must have the full size of `width` ×
/// `height`. `mapper` must be a tone mapper for PQ. The result has 4 bytes per
/// pixel and no padding between rows.
pub fn render(
    reshaping: &Reshaping,
    mapper: &mut ToneMapper,
    planes: [(&[u8], usize); 3],
    width: usize,
    height: usize,
) -> Vec<u8> {
    let rows = |y: usize| planes.map(|(data, stride)| &data[y * stride..][..width * 2]);
    mapper.ready_reshaped_detail(reshaping, width, height, rows);
    let mapper = &*mapper;
    bgra_rows(width, height, |y, out| {
        mapper.reshaped_row(reshaping, y, rows(y), out);
    })
}

// Its frames are other tests' too.
#[cfg(test)]
#[path = "tests/dovi.rs"]
pub mod tests;
