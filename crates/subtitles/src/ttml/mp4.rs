//! Reads TTML in MP4 (ISO/IEC 14496-30) and in Smooth Streaming files (ISMV).
//!
//! Each sample is a whole document. FFmpeg can demux these samples but has no
//! decoder for them.

use super::{Document, Shown};

/// Codec tag of TTML in MP4, `stpp`, as FFmpeg gives it.
///
/// The times in these documents are times on the timeline of the track.
pub const TAG: u32 = u32::from_le_bytes(*b"stpp");
/// Codec tag of TTML in Smooth Streaming files, `dfxp`.
///
/// The times in these documents start at 0 for each sample.
pub const ISMV_TAG: u32 = u32::from_le_bytes(*b"dfxp");

/// Reads a sample and returns what shows while it lasts.
///
/// `tag` is the codec tag of the track. `start` and `end` are the times of the
/// sample in seconds, and an `end` of `None` means the end of the media. The
/// times of the cues are on the timeline of the track, and they are cut to the
/// time of the sample.
///
/// Returns `None` if the sample is not TTML.
pub fn sample(bytes: &[u8], tag: u32, (start, end): (f64, Option<f64>)) -> Option<Vec<Shown>> {
    let offset = if tag == ISMV_TAG { start } else { 0.0 };
    let till = end.unwrap_or(f64::INFINITY);
    let mut cues = Document::read(bytes)?.cues;
    cues.retain_mut(|cue| {
        cue.start = (cue.start + offset).max(start);
        let ends = cue.end.map_or(till, |end| (end + offset).min(till));
        cue.end = ends.is_finite().then_some(ends);
        cue.start < ends
    });
    Some(cues)
}

#[cfg(test)]
#[path = "tests/mp4.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/mp4_properties.rs"]
mod properties;
