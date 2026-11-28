//! TTML in MP4 (`stpp`, ISO/IEC 14496-30), which FFmpeg demuxes but has
//! no decoder for, and in ISMV (`dfxp`): each sample a document of what
//! shows while it lasts, timed on the track's timeline, or, ISMV's, from
//! the sample's start.

use super::{Document, Shown};

/// MP4's sample entry's code, as FFmpeg gives it.
pub const TAG: u32 = u32::from_le_bytes(*b"stpp");
/// ISMV's, whose documents are timed from their samples' starts.
pub const ISMV_TAG: u32 = u32::from_le_bytes(*b"dfxp");

/// What a sample of a track tagged `tag` shows from `start` till `end`
/// (seconds on the track's timeline; `None` where it lasts till the
/// media's end): its document's cues, each within it. None where it
/// isn't TTML.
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
