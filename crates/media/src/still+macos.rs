//! Stills from the frames that macOS keeps in the memory of the GPU.

use anyhow::Result;
use ffmpeg::frame;
use ffmpeg_next as ffmpeg;

use super::{Still, dolby_vision, from_bgra, of_frame};
use crate::dovi::Reshaping;
use crate::hdr::{self, ToneMapper, Transfer, tone_mapped};
use crate::picture::{Frame, Look};

/// Copies the picture that `frame` shows, as
/// [`still::shown`](crate::still::shown) describes.
///
/// # Errors
///
/// Returns an error if the picture cannot be read back from the GPU or
/// converted.
pub fn shown(frame: &Frame, look: Look, keep_hdr: bool) -> Result<Still> {
    let read = frame.read()?;
    if let Some(reshaping) = frame.reshaping() {
        return reshaped(&read, reshaping, look, keep_hdr);
    }
    of_frame(&read, look, keep_hdr)
}

/// Copies the samples of `frame` to main memory, as
/// [`still::read_back`](crate::still::read_back) describes.
///
/// # Errors
///
/// Returns an error if the samples cannot be read.
pub fn read_back(frame: &Frame) -> Result<Option<frame::Video>> {
    if frame.reshaping().is_some() {
        return Ok(None);
    }
    frame.read().map(Some)
}

/// Dolby Vision read back as decoded, its reshaping apart: kept, or tone
/// mapped for an SDR screen as `look` says, by its own curve for the shot
/// where it's shown so.
pub(super) fn reshaped(
    frame: &frame::Video,
    reshaping: &Reshaping,
    look: Look,
    keep_hdr: bool,
) -> Result<Still> {
    let kept = dolby_vision(frame, reshaping)?;
    if keep_hdr {
        return Ok(kept);
    }
    let mut mapper = ToneMapper::new(Transfer::Pq);
    mapper.set_gamma(look.gamma_of(true));
    mapper.set_peak(reshaping.peak_nits());
    mapper.set_shot_curve(hdr::shot_curve(frame, look.tone).as_ref());
    mapper.set_tone_curve(look.tone.curve);
    let rgb48: Vec<u8> = kept
        .pixels
        .iter()
        .flatten()
        .flat_map(|c| c.to_le_bytes())
        .collect();
    let (width, height) = (kept.width as usize, kept.height as usize);
    let bgra = tone_mapped(&mut mapper, &rgb48, width * 6, width, height);
    Ok(from_bgra(kept.width, kept.height, &bgra, false))
}
