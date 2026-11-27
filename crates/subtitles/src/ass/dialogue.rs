//! An ASS event's fields, as FFmpeg decodes it.

use super::script::{Script, integer};

/// A dialogue line as FFmpeg gives it: its ReadOrder and Layer, then the
/// fields its script's `[Events]` Format line lists after Layer, Start
/// and End, `Style,Name,MarginL,MarginR,MarginV,Effect,Text` unless it
/// says otherwise (older versions gave the whole `Dialogue:` line, with
/// its times).
#[derive(Debug, PartialEq)]
pub struct Dialogue<'a> {
    /// Which of its track's lines it is, as FFmpeg numbers them in the
    /// order they're in the file; none in an older one's whole line.
    pub read_order: Option<i32>,
    /// Drawn over lines on lower layers, and kept out of the way of only
    /// those on its own.
    pub layer: i32,
    pub style: &'a str,
    /// Margins the line sets in place of its style's: none where it says 0.
    pub margins: [Option<f32>; 3],
    pub text: &'a str,
}

/// Where an event's fields are after the three a Format line starts with,
/// as libass finds them by their names.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Fields {
    /// How many there are, up to the text, which takes the rest.
    count: usize,
    style: Option<usize>,
    margins: [Option<usize>; 3],
}

impl Fields {
    /// FFmpeg's, and a Format line's that doesn't say.
    pub(super) const FFMPEG: Self = Self {
        count: 7,
        style: Some(0),
        margins: [Some(2), Some(3), Some(4)],
    };

    /// As an `[Events]` Format line lists them; FFmpeg's if it has no
    /// text.
    pub(super) fn of(format: &str) -> Self {
        let mut fields = Self {
            count: 0,
            style: None,
            margins: [None; 3],
        };
        for (at, name) in format.split(',').map(str::trim).skip(3).enumerate() {
            let is = |field: &str| name.eq_ignore_ascii_case(field);
            if is("text") {
                fields.count = at + 1;
                return fields;
            }
            let place = if is("style") {
                &mut fields.style
            } else if let Some(margin) = ["marginl", "marginr", "marginv"].into_iter().position(is)
            {
                &mut fields.margins[margin]
            } else {
                continue;
            };
            *place = Some(at);
        }
        Self::FFMPEG
    }
}

impl<'a> Dialogue<'a> {
    /// `line`, in FFmpeg's fields.
    pub fn parse(line: &'a str) -> Self {
        Self::read(line, Fields::FFMPEG)
    }

    /// `line`, in the fields `script`'s `[Events]` Format line lists.
    pub fn of(line: &'a str, script: &Script) -> Self {
        Self::read(line, script.events)
    }

    fn read(line: &'a str, fields: Fields) -> Self {
        // FFmpeg's ReadOrder and Layer, or the Layer, Start and End of an
        // older one's whole line.
        let whole = line.strip_prefix("Dialogue:");
        let before = if whole.is_some() { 3 } else { 2 };
        let count = before + fields.count;
        let mut dialogue = Self::text(line);
        for (at, part) in whole.unwrap_or(line).splitn(count, ',').enumerate() {
            let Some(field) = at.checked_sub(before) else {
                match (whole, at) {
                    (None, 0) => dialogue.read_order = Some(integer(part)),
                    (None, 1) | (Some(_), 0) => dialogue.layer = integer(part),
                    _ => {}
                }
                continue;
            };
            let field = Some(field);
            if field == fields.style {
                dialogue.style = part.trim();
            }
            for (margin, place) in dialogue.margins.iter_mut().zip(fields.margins) {
                if field == place {
                    // Any but 0, as libass has it.
                    *margin = Some(integer(part)).filter(|n| *n != 0).map(|n| n as f32);
                }
            }
            if at + 1 == count {
                dialogue.text = part;
                return dialogue;
            }
        }
        // Too few to be a line: all of it is its text.
        Self::text(line)
    }

    /// Only `text`, in the Default style on layer 0.
    fn text(text: &'a str) -> Self {
        Self {
            read_order: None,
            layer: 0,
            style: "",
            margins: [None; 3],
            text,
        }
    }
}

#[cfg(test)]
#[path = "tests/dialogue.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/dialogue_properties.rs"]
mod properties;
