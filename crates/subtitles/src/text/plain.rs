//! Text as it is: what FFmpeg decodes of a text format that isn't turned
//! into ASS.

use crate::cue::{CharStyle, Placement, Text, build_text};

/// Plain text, as it is: its lines trimmed, blank ones dropped.
pub fn parse_plain(source: &str) -> Option<Text> {
    let mut chars = Vec::with_capacity(source.len());
    for line in source
        .split('\n')
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        if !chars.is_empty() {
            chars.push(('\n', CharStyle::default()));
        }
        chars.extend(line.chars().map(|c| (c, CharStyle::default())));
    }
    build_text(chars, Placement::Bottom, None)
}

#[cfg(test)]
#[path = "tests/plain_properties.rs"]
mod properties;
