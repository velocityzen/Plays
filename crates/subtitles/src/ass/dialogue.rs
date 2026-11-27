//! An ASS event's fields, as FFmpeg decodes it.

use super::script::{Script, integer};
use crate::cue::{Scroll, ScrollDirection};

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
    /// Its Effect: a Banner or Scroll that moves it, say.
    pub effect: &'a str,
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
    effect: Option<usize>,
}

impl Fields {
    /// FFmpeg's, and a Format line's that doesn't say.
    pub(super) const FFMPEG: Self = Self {
        count: 7,
        style: Some(0),
        margins: [Some(2), Some(3), Some(4)],
        effect: Some(5),
    };

    /// As an `[Events]` Format line lists them; FFmpeg's if it has no
    /// text.
    pub(super) fn of(format: &str) -> Self {
        let mut fields = Self {
            count: 0,
            style: None,
            margins: [None; 3],
            effect: None,
        };
        for (at, name) in format.split(',').map(str::trim).skip(3).enumerate() {
            let is = |field: &str| name.eq_ignore_ascii_case(field);
            if is("text") {
                fields.count = at + 1;
                return fields;
            }
            let place = if is("style") {
                &mut fields.style
            } else if is("effect") {
                &mut fields.effect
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
            if field == fields.effect {
                // Spaces and tabs aside, as libass reads a field.
                dialogue.effect = part.trim_matches([' ', '\t']);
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
            effect: "",
            text,
        }
    }

    /// How its Effect moves it, as libass reads one: `Banner;delay`, from
    /// the right edge, or from the left with `;1` after; `Scroll up;y;y;
    /// delay` or `Scroll down`, between those heights, from the bottom or
    /// the top. Its numbers are those after its first three `;`s, the
    /// rest passed over. The delay is in `script`'s LayoutRes if it has one.
    pub(super) fn scroll(&self, script: &Script) -> Option<Scroll> {
        let mut values = [0; 3];
        let mut count = 0;
        for (value, part) in values.iter_mut().zip(self.effect.split(';').skip(1)) {
            *value = atoi(part);
            count += 1;
        }
        let layout = script.layout;
        let (direction, delay, between, layout) = if self.effect.starts_with("Banner;") {
            let direction = if values[1] != 0 {
                ScrollDirection::Right
            } else {
                ScrollDirection::Left
            };
            (direction, values[0], [0.0; 2], layout.map(|(x, _)| x))
        } else {
            let direction = if self.effect.starts_with("Scroll up;") {
                ScrollDirection::Up
            } else if self.effect.starts_with("Scroll down;") {
                ScrollDirection::Down
            } else {
                return None;
            };
            if count < 3 {
                return None;
            }
            let [a, b, ..] = values.map(|value| value as f32);
            (
                direction,
                values[2],
                [a.min(b), a.max(b)],
                layout.map(|(_, y)| y),
            )
        };
        Some(Scroll {
            direction,
            between,
            delay,
            layout,
            since: 0,
        })
    }
}

/// A whole number as C's `atoi` reads it: spaces, a sign and the digits
/// there are, the most a 64-bit long holds past it, then its lowest 32
/// bits; 0 without any.
fn atoi(value: &str) -> i32 {
    let value = value.trim_start_matches([' ', '\t', '\n', '\x0b', '\x0c', '\r']);
    let (negative, digits) = match value.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, value.strip_prefix('+').unwrap_or(value)),
    };
    let long = digits
        .bytes()
        .take_while(u8::is_ascii_digit)
        .fold(0_i64, |n, digit| {
            let digit = i64::from(digit - b'0');
            let n = n.saturating_mul(10);
            if negative {
                n.saturating_sub(digit)
            } else {
                n.saturating_add(digit)
            }
        });
    long as i32
}

#[cfg(test)]
#[path = "tests/dialogue.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/dialogue_properties.rs"]
mod properties;
