//! Text as it is: what FFmpeg decodes of a text format that isn't turned
//! into ASS.

use crate::cue::{Align, CharStyle, Placement, Text, TextBuilder};

/// Plain text, as it is: its lines trimmed, blank ones dropped.
pub fn parse_plain(source: &str) -> Option<Text> {
    let mut text = TextBuilder::with_capacity(source.len());
    let mut first = true;
    for line in source
        .split('\n')
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        if !first {
            text.push('\n', CharStyle::default());
        }
        first = false;
        for c in line.chars() {
            text.push(c, CharStyle::default());
        }
    }
    text.finish((Placement::Bottom, Align::Center), None)
}

#[cfg(test)]
#[path = "tests/plain_properties.rs"]
mod properties;
