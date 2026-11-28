//! A timed text track's sample entry, its fields as FFmpeg gives them
//! (its extradata): its display flags, justification, background,
//! default style and fonts (`ftab`). Its default text box is passed over.

use std::sync::Arc;

use crate::webvtt::mp4::boxes;
use crate::{Align, Placement};

/// The display flag of karaoke that highlights everything up to the
/// characters it sings, not those alone.
pub const CONTINUOUS_KARAOKE: u32 = 0x800;

/// What a track's samples start from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub flags: u32,
    /// Where its text goes, as its justification says, down and across.
    pub placement: Placement,
    pub align: Align,
    /// Its text box's background, 0xRRGGBBAA, which highlighted text
    /// takes as its own color where no highlight color is given.
    pub background: u32,
    pub style: Style,
    /// Its fonts' IDs and names.
    pub fonts: Vec<(u16, Arc<str>)>,
}

/// How a run of characters looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    /// Its font's ID, in its entry's `fonts`.
    pub font: u16,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// How tall its letters are, in its track's pixels.
    pub size: u8,
    /// 0xRRGGBBAA.
    pub color: u32,
}

impl Default for Entry {
    /// As FFmpeg's decoder starts a track whose entry it can't read: at
    /// the bottom, in the middle, white on black.
    fn default() -> Self {
        Self {
            flags: 0,
            placement: Placement::Bottom,
            align: Align::Center,
            background: 0x0000_00FF,
            style: Style::default(),
            fonts: Vec::new(),
        }
    }
}

impl Default for Style {
    fn default() -> Self {
        Self {
            font: 0,
            bold: false,
            italic: false,
            underline: false,
            // As FFmpeg's decoder starts a track without one.
            size: 16,
            color: 0xFFFF_FFFF,
        }
    }
}

impl Entry {
    /// The entry whose fields, from its display flags on, are `fields`;
    /// the default where they stop before its default style's end. Its
    /// fonts are those its font table has room for.
    pub fn read(fields: &[u8]) -> Self {
        let mut entry = Self::of(fields).unwrap_or_default();
        let mut tables = boxes(fields.get(30..).unwrap_or_default());
        if let Some((_, table)) = tables.find(|(kind, _)| kind == b"ftab") {
            entry.fonts = fonts(table);
        }
        entry
    }

    fn of(fields: &[u8]) -> Option<Self> {
        let (flags, rest) = fields.split_first_chunk::<4>()?;
        let (&[across, down], rest) = rest.split_first_chunk::<2>()?;
        let (background, rest) = rest.split_first_chunk::<4>()?;
        // Past its default text box, and its default style's first and
        // last character, both 0.
        let style = rest.get(12..)?.first_chunk::<8>()?;
        Some(Self {
            flags: u32::from_be_bytes(*flags),
            placement: match down.cast_signed() {
                0 => Placement::Top,
                1 => Placement::Middle,
                _ => Placement::Bottom,
            },
            align: match across.cast_signed() {
                0 => Align::Left,
                -1 => Align::Right,
                _ => Align::Center,
            },
            background: u32::from_be_bytes(*background),
            style: Style::read(style),
            fonts: Vec::new(),
        })
    }

    /// The name of its font `id`, if it has one.
    pub fn font(&self, id: u16) -> Option<&Arc<str>> {
        self.fonts
            .iter()
            .find_map(|(known, name)| (*known == id).then_some(name))
    }
}

/// A font table's fonts: as many as it counts, of those it has room for.
fn fonts(table: &[u8]) -> Vec<(u16, Arc<str>)> {
    let Some((count, mut rest)) = table.split_first_chunk::<2>() else {
        return Vec::new();
    };
    let count = usize::from(u16::from_be_bytes(*count));
    let mut fonts = Vec::with_capacity(count.min(rest.len() / 3));
    while fonts.len() < count {
        let Some((&[a, b, length], after)) = rest.split_first_chunk::<3>() else {
            break;
        };
        let Some((name, after)) = after.split_at_checked(usize::from(length)) else {
            break;
        };
        fonts.push((
            u16::from_be_bytes([a, b]),
            String::from_utf8_lossy(name).into(),
        ));
        rest = after;
    }
    fonts
}

impl Style {
    /// The style of a style record's last eight bytes, its font ID on:
    /// its face's flags (1 bold, 2 italic, 4 underlined), size and color.
    pub fn read(record: &[u8; 8]) -> Self {
        let [a, b, face, size, color @ ..] = *record;
        Self {
            font: u16::from_be_bytes([a, b]),
            bold: face & 1 != 0,
            italic: face & 2 != 0,
            underline: face & 4 != 0,
            size,
            color: u32::from_be_bytes(color),
        }
    }
}

#[cfg(test)]
#[path = "tests/entry.rs"]
mod tests;
