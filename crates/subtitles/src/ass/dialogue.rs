//! An ASS event's fields, as FFmpeg decodes it.

use super::script::number;

/// A dialogue line as FFmpeg gives it:
/// `ReadOrder,Layer,Style,Name,MarginL,MarginR,MarginV,Effect,Text` (older
/// versions gave the whole `Dialogue:` line, with its times).
#[derive(Debug, PartialEq)]
pub struct Dialogue<'a> {
    pub style: &'a str,
    /// Margins the line sets in place of its style's: none where it says 0.
    pub margins: [Option<f32>; 3],
    pub text: &'a str,
}

impl<'a> Dialogue<'a> {
    pub fn parse(line: &'a str) -> Self {
        let (count, style) = if line.starts_with("Dialogue:") {
            (10, 3)
        } else {
            (9, 2)
        };
        let parts: Vec<&str> = line.splitn(count, ',').collect();
        if parts.len() < count {
            return Self {
                style: "",
                margins: [None; 3],
                text: line,
            };
        }
        let margin = |at: usize| number(parts[style + 2 + at]).filter(|margin| *margin > 0.0);
        Self {
            style: parts[style].trim(),
            margins: [margin(0), margin(1), margin(2)],
            text: parts[count - 1],
        }
    }
}

#[cfg(test)]
#[path = "tests/dialogue.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/dialogue_properties.rs"]
mod properties;
