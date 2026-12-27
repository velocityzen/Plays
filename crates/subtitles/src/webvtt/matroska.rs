//! Reads WebVTT in Matroska (`S_TEXT/WEBVTT`).
//!
//! FFmpeg can demux these tracks but does not recognize the format. The
//! private data of the track is the WebVTT header, and each block has the text
//! of one cue. The settings and the name of the cue are in an addition to the
//! block.

use super::Header;

/// ID of the block addition that has the settings and the name of a cue.
pub const ADDITION: u64 = 1;

/// Returns `true` if the private data of a track is a WebVTT header.
///
/// FFmpeg gives the private data as the extradata of the stream.
pub fn is_header(private: &[u8]) -> bool {
    private
        .strip_prefix(b"WEBVTT")
        .is_some_and(|rest| matches!(rest.first(), None | Some(b' ' | b'\t' | b'\n' | b'\r')))
}

/// Reads the header of a track from its private data.
pub fn header(private: &[u8]) -> Header {
    Header::read(private)
}

/// Splits the addition of a block into the settings and the name of the cue.
///
/// The settings are on the first line, and the name is on the second line. An
/// empty line gives `None`.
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
