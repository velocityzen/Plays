//! Pictures read back from the GPU's surfaces, Dolby Vision's reshaping
//! apart.

use anyhow::Result;
use ffmpeg::frame;
use ffmpeg_next as ffmpeg;

use super::{Still, dolby_vision, from_bgra, of_frame};
use crate::media::dovi::Reshaping;
use crate::media::hdr::{self, ToneMapper, Transfer, tone_mapped};
use crate::media::picture::{self, Frame, gamma};

/// The picture in `frame`'s surface, as `shown` says.
pub fn shown(frame: &Frame, keep_hdr: bool) -> Result<Still> {
    let read = frame.read()?;
    if let Some(reshaping) = frame.reshaping() {
        return reshaped(&read, reshaping, keep_hdr);
    }
    of_frame(&read, keep_hdr)
}

/// `frame`'s samples, as `still::read_back` says.
pub fn read_back(frame: &Frame) -> Result<Option<frame::Video>> {
    if frame.reshaping().is_some() {
        return Ok(None);
    }
    frame.read().map(Some)
}

/// Dolby Vision read back as decoded, its reshaping apart: kept, or tone
/// mapped for an SDR screen as a player shows it, by its own curve for the
/// shot where it's shown so.
pub(super) fn reshaped(
    frame: &frame::Video,
    reshaping: &Reshaping,
    keep_hdr: bool,
) -> Result<Still> {
    let kept = dolby_vision(frame, reshaping)?;
    if keep_hdr {
        return Ok(kept);
    }
    let mut mapper = ToneMapper::new(Transfer::Pq);
    mapper.set_gamma(gamma(true));
    mapper.set_peak(reshaping.peak_nits());
    mapper.set_shot_curve(hdr::shot_curve(frame).as_ref());
    mapper.set_tone_curve(picture::tone_mapping().curve);
    let rgb48: Vec<u8> = kept
        .pixels
        .iter()
        .flatten()
        .flat_map(|c| c.to_le_bytes())
        .collect();
    let (width, height) = (kept.width as usize, kept.height as usize);
    let bgra = tone_mapped(&mapper, &rgb48, width * 6, width, height);
    Ok(from_bgra(kept.width, kept.height, &bgra, false))
}
