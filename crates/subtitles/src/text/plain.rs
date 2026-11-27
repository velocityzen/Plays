//! Text as it is: what FFmpeg decodes of a text format that isn't turned
//! into ASS.

use crate::cue::{CharStyle, Placement, Text, build_text};

/// Plain text, as it is.
pub fn parse_plain(source: &str) -> Option<Text> {
    let chars = source.chars().map(|c| (c, CharStyle::default())).collect();
    build_text(chars, Placement::Bottom, None)
}

#[cfg(test)]
#[path = "tests/plain_properties.rs"]
mod properties;
