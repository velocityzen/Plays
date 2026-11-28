//! WebVTT in Matroska (`S_TEXT/WEBVTT`), which FFmpeg demuxes but
//! doesn't name: a track's header its codec's private data, each block a
//! cue's payload, and its settings and identifier the block's addition
//! of ID 1, a line each.

use super::Header;

/// The ID of a block's addition that holds its cue's settings and
/// identifier.
pub const ADDITION: u64 = 1;

/// Whether a subtitle track's private data (FFmpeg's extradata) is a
/// WebVTT header, as an `S_TEXT/WEBVTT` track's is.
pub fn is_header(private: &[u8]) -> bool {
    private
        .strip_prefix(b"WEBVTT")
        .is_some_and(|rest| matches!(rest.first(), None | Some(b' ' | b'\t' | b'\n' | b'\r')))
}

/// The STYLE and REGION blocks of a track's header, its private data.
pub fn header(private: &[u8]) -> Header {
    Header::read(private).unwrap_or_default()
}

/// The settings and identifier a block's `addition` says, each where it
/// says one: its first line and its second.
pub fn addition(addition: &str) -> (Option<&str>, Option<&str>) {
    let mut lines = addition
        .split('\n')
        .map(|line| Some(line.trim_end_matches('\r')).filter(|line| !line.is_empty()));
    (lines.next().flatten(), lines.next().flatten())
}

#[cfg(test)]
#[path = "tests/matroska.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/matroska_properties.rs"]
mod properties;
