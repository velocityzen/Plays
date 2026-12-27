//! Reads plain text.

use crate::cue::{Align, Placement, Span, Text, TextBuilder};

/// Reads plain text, in which nothing is markup.
///
/// Spaces at the start and end of the rows are removed, and so are blank rows.
/// The text goes to the bottom center. Returns `None` if there is no text.
pub fn parse_plain(source: &str) -> Option<Text> {
    let mut text = TextBuilder::with_capacity(source.len());
    let mut first = true;
    for line in source
        .split('\n')
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        if !first {
            text.push('\n', Span::default());
        }
        first = false;
        for c in line.chars() {
            text.push(c, Span::default());
        }
    }
    text.finish((Placement::Bottom, Align::Center), None)
}

#[cfg(test)]
#[path = "tests/plain_properties.rs"]
mod properties;
