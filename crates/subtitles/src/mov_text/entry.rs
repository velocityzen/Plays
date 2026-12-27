//! The description of a timed text track, which its samples start from.

use std::sync::Arc;

use crate::mp4::boxes;
use crate::webvtt::{Anchor, CueBox, Line};
use crate::{Align, Marquee, Placement, ScrollDirection, TextBox};

/// Flag for karaoke that highlights all words up to the one that is sung.
///
/// Without it, only the current word is highlighted.
pub const CONTINUOUS_KARAOKE: u32 = 0x800;
/// Flag for text that scrolls into its box.
pub const SCROLL_IN: u32 = 0x20;
/// Flag for text that scrolls out of its box.
pub const SCROLL_OUT: u32 = 0x40;
const DIRECTION: u32 = 0x180;

/// The description of a timed text track.
///
/// The `Default` value has white text at the bottom center, on a black
/// background.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Display flags, for example [`SCROLL_IN`] and [`CONTINUOUS_KARAOKE`].
    pub flags: u32,
    /// Vertical place of the text in its box.
    pub placement: Placement,
    /// Horizontal alignment of the text in its box.
    pub align: Align,
    /// Background color of the text box, as `0xRRGGBBAA`.
    ///
    /// Highlighted text gets this color if the sample does not give a
    /// highlight color.
    pub background: u32,
    /// Top, left, bottom and right of the default text box, in pixels of the
    /// track.
    pub text_box: [i16; 4],
    /// Default style of the text.
    pub style: Style,
    /// ID and name of each font.
    pub fonts: Vec<(u16, Arc<str>)>,
    /// Position of the track on the picture.
    ///
    /// [`Entry::read`] sets it to `None`, because only the description of the
    /// file has it. Without it, the text goes to its default place.
    pub frame: Option<Frame>,
}

/// The size of the picture, and the region of a text track on it.
///
/// All values are in pixels of the movie.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// Width and height of the picture.
    pub picture: (f64, f64),
    /// Left, top, width and height of the region.
    pub region: [f64; 4],
}

/// The style of a run of characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    /// ID of the font in [`Entry::fonts`].
    pub font: u16,
    /// Whether the characters are bold.
    pub bold: bool,
    /// Whether the characters are italic.
    pub italic: bool,
    /// Whether the characters are underlined.
    pub underline: bool,
    /// Font size, in pixels of the track. The default is 16.
    pub size: u8,
    /// Text color, as `0xRRGGBBAA`. The default is white.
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
    /// Reads the description of a track.
    ///
    /// `fields` starts at the display flags, as in the extradata that FFmpeg
    /// gives. If the data is too short, the result has the default values.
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

    /// Returns the place of a text on the picture, and the box that clips it.
    ///
    /// `text_box` has the top, left, bottom and right of the box, in pixels of
    /// the track. If it is empty, the whole region of the track is the box.
    ///
    /// The other argument has three times in seconds. They are the length of
    /// the sample, the start of the cue in the sample, and the time that
    /// scrolling text stays still. The text does not scroll if the length is
    /// `None`.
    ///
    /// Returns `None` if [`Entry::frame`] is not set, or if both the box and
    /// the region are empty.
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

    /// Returns the name of the font with the given ID, or `None` if there is
    /// none.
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
    /// Reads the last eight bytes of a style record.
    ///
    /// They are the font ID, the flags for bold, italic and underline, the
    /// size and the color.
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
