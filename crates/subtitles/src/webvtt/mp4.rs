//! Reads WebVTT in MP4 (ISO/IEC 14496-30).
//!
//! FFmpeg can demux these samples but does not recognize the format. A sample
//! has the cues that show while it lasts, or says that nothing shows.

use std::borrow::Cow;

use super::Header;
use crate::mp4::boxes;

/// Codec tag of WebVTT in MP4, `wvtt`, as FFmpeg gives it.
pub const TAG: u32 = u32::from_le_bytes(*b"wvtt");

/// The parts of a cue in a sample.
///
/// Bytes that are not valid UTF-8 are replaced.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parts<'a> {
    /// Name of the cue, if it has one.
    pub identifier: Option<Cow<'a, str>>,
    /// Settings that place the cue, if it has any.
    pub settings: Option<Cow<'a, str>>,
    /// Text of the cue, with its markup.
    pub payload: Cow<'a, str>,
}

/// Reads the header of a track from the boxes in its sample entry.
///
/// FFmpeg does not give these boxes.
/// [`moov::read_file`](crate::moov::read_file) reads them from the file.
pub fn header(boxes: &[u8]) -> Header {
    of_kind(boxes, *b"vttC").map_or_else(Header::default, Header::read)
}

/// Returns the cues of a sample, in order.
///
/// There are none if the sample says that nothing shows.
pub fn cues(sample: &[u8]) -> impl Iterator<Item = Parts<'_>> {
    boxes(sample)
        .filter(|(kind, _)| kind == b"vttc")
        .filter_map(|(_, cue)| {
            let text = |kind| of_kind(cue, kind).map(String::from_utf8_lossy);
            Some(Parts {
                identifier: text(*b"iden"),
                settings: text(*b"sttg"),
                payload: text(*b"payl")?,
            })
        })
}

/// The content of the first box of `kind` in `bytes`.
fn of_kind(bytes: &[u8], kind: [u8; 4]) -> Option<&[u8]> {
    boxes(bytes)
        .find(|(known, _)| *known == kind)
        .map(|(_, content)| content)
}

#[cfg(test)]
#[path = "tests/mp4.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/mp4_properties.rs"]
mod properties;
