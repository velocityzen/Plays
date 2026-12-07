//! A timed text track's sample entry, its fields as FFmpeg gives them
//! (its extradata): its display flags, justification, background,
//! default text box, default style and fonts (`ftab`); and where its
//! track is on the picture, which its file's movie says (`Frame`).

use std::sync::Arc;

use crate::mp4::boxes;
use crate::webvtt::{Anchor, CueBox, Line};
use crate::{Align, Marquee, Placement, ScrollDirection, TextBox};

/// The display flag of karaoke that highlights everything up to the
/// characters it sings, not those alone.
pub const CONTINUOUS_KARAOKE: u32 = 0x800;
/// The display flags of text scrolled in, and out, and the way it's
/// scrolled (`direction`).
pub const SCROLL_IN: u32 = 0x20;
pub const SCROLL_OUT: u32 = 0x40;
const DIRECTION: u32 = 0x180;

/// What a track's samples start from.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub flags: u32,
    /// Where its text goes, as its justification says, down and across.
    pub placement: Placement,
    pub align: Align,
    /// Its text box's background, 0xRRGGBBAA, which highlighted text
    /// takes as its own color where no highlight color is given.
    pub background: u32,
    /// Its default text box: its top, left, bottom and right, in its
    /// track's pixels from its region's top left.
    pub text_box: [i16; 4],
    pub style: Style,
    /// Its fonts' IDs and names.
    pub fonts: Vec<(u16, Arc<str>)>,
    /// Where its track is on the picture, where its file says.
    pub frame: Option<Frame>,
}

/// Where a track's text region is on its movie's picture: the picture's
/// width and height, and the region's left, top, width and height, in
/// the movie's pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub picture: (f64, f64),
    pub region: [f64; 4],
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
            text_box: [0; 4],
            style: Style::default(),
            fonts: Vec::new(),
            frame: None,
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
        let (text_box, rest) = rest.split_first_chunk::<8>()?;
        // Past its default style's first and last character, both 0.
        let style = rest.get(4..)?.first_chunk::<8>()?;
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
            text_box: text_box_of(text_box),
            style: Style::read(style),
            fonts: Vec::new(),
            frame: None,
        })
    }

    /// Where `text_box` (a sample's, else its default) puts its text on
    /// the picture, as its justification lines it up in it; clipped to
    /// it, and scrolled through it over a sample `length` seconds long,
    /// its cue from `from` seconds into it, held still for `delay`
    /// seconds, where its display flags say. An empty box is its region;
    /// none where that's empty too, or where it isn't known.
    pub fn placed(
        &self,
        text_box: [i16; 4],
        (length, from, delay): (Option<f64>, f64, f64),
    ) -> Option<(CueBox, TextBox)> {
        let [left, top, right, bottom] = self.rect(text_box)?;
        let (at, anchor) = match self.placement {
            Placement::Top => (top, Anchor::Start),
            Placement::Middle => (f64::midpoint(top, bottom), Anchor::Center),
            Placement::Bottom => (bottom, Anchor::End),
        };
        let scrolls = (self.flags & SCROLL_IN != 0, self.flags & SCROLL_OUT != 0);
        let marquee = length
            .filter(|&length| length > 0.0 && scrolls != (false, false))
            .map(|length| Marquee {
                direction: match self.flags & DIRECTION {
                    0 => ScrollDirection::Up,
                    0x80 => ScrollDirection::Left,
                    0x100 => ScrollDirection::Down,
                    _ => ScrollDirection::Right,
                },
                scrolls,
                delay: (delay / length).clamp(0.0, 1.0) as f32,
                length: length as f32,
                from: (from / length) as f32,
                at: (from / length) as f32,
            });
        let cue_box = CueBox {
            line: Some(Line::Share {
                at: at as f32,
                anchor,
            }),
            across: Some((left as f32, (right - left) as f32)),
            align: self.align,
            region: None,
        };
        let text_box = TextBox {
            rect: [left, top, right, bottom].map(|share| share as f32),
            marquee,
        };
        Some((cue_box, text_box))
    }

    /// `text_box`'s left, top, right and bottom, as shares of the
    /// picture's width and height; or, where it's empty, its region's.
    /// A region at the picture's top left and not as tall as it is one a
    /// remux took the offset from, as FFmpeg's writes a track's header:
    /// it goes back where subtitles go, at the bottom, in the middle.
    fn rect(&self, [top, left, bottom, right]: [i16; 4]) -> Option<[f64; 4]> {
        let Frame {
            picture: (width, height),
            region: [x, y, wide, high],
        } = self.frame?;
        let (x, y) = if x == 0.0 && y == 0.0 && wide > 0.0 && high > 0.0 && high < height {
            ((width - wide).max(0.0) / 2.0, height - high)
        } else {
            (x, y)
        };
        let [top, left, bottom, right] = [top, left, bottom, right].map(f64::from);
        let [left, top, right, bottom] = if right > left && bottom > top {
            [x + left, y + top, x + right, y + bottom]
        } else if wide > 0.0 && high > 0.0 {
            [x, y, x + wide, y + high]
        } else {
            return None;
        };
        (width > 0.0 && height > 0.0).then_some([
            left / width,
            top / height,
            right / width,
            bottom / height,
        ])
    }

    /// The name of its font `id`, if it has one.
    pub fn font(&self, id: u16) -> Option<&Arc<str>> {
        self.fonts
            .iter()
            .find_map(|(known, name)| (*known == id).then_some(name))
    }
}

/// A box record's top, left, bottom and right.
pub(super) fn text_box_of(record: &[u8; 8]) -> [i16; 4] {
    let [a, b, c, d, e, f, g, h] = *record;
    [[a, b], [c, d], [e, f], [g, h]].map(i16::from_be_bytes)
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

#[cfg(test)]
#[path = "tests/entry_properties.rs"]
mod properties;
