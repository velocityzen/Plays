//! Decodes CEA-708 captions, for which FFmpeg has no decoder.
//!
//! Only service 1 is read, which carries the main captions. Its text is
//! written into windows, and each window becomes one text with its own place
//! on the picture. The fonts, sizes, edges, window colors and effects of the
//! captions are not kept, because the settings give the look.

use crate::cue::{Align, Placement, Span, Text, TextBuilder};
use crate::webvtt::{Anchor, CueBox, Line};

/// The service read: the main captions.
const SERVICE: u8 = 1;

/// A service's windows.
const WINDOWS: usize = 8;

/// How far the grid's anchors reach down, and across on wide pictures and
/// on 4:3 ones; and the columns of text across each.
const GRID_DOWN: f32 = 75.0;
const GRID_ACROSS: [f32; 2] = [210.0, 160.0];
const GRID_COLUMNS: [f32; 2] = [42.0, 32.0];

/// The share of the picture's edges the grid keeps clear of: it covers
/// the safe title area, its middle 80%.
const SAFE: f32 = 0.1;

/// A decoder for the CEA-708 captions of one video.
#[derive(Debug)]
pub struct Cea708 {
    /// The DTVCC packet being gathered, and how long it's to be.
    packet: Vec<u8>,
    size: usize,
    service: Service,
    /// Which of the grid's widths anchors are across: 0 for a wide
    /// picture's, 1 for 4:3.
    grid: usize,
}

impl Cea708 {
    /// Creates a decoder.
    ///
    /// `wide` says whether the picture is 16:9. Otherwise it is 4:3, and the
    /// captions use a grid with fewer columns. [`Cea708::is_wide`] calculates
    /// it.
    pub fn new(wide: bool) -> Self {
        Self {
            packet: Vec::with_capacity(128),
            size: 0,
            service: Service::default(),
            grid: usize::from(!wide),
        }
    }

    /// Returns `true` if the shape of a picture is closer to 16:9 than to 4:3.
    ///
    /// The first argument is the width and height of the picture, in pixels.
    /// `shape` is the width of one pixel divided by its height.
    pub fn is_wide((width, height): (u32, u32), shape: f64) -> bool {
        f64::from(width) * shape > f64::from(height) * (4.0 / 3.0 + 16.0 / 9.0) / 2.0
    }

    /// Reads triplets, which have three bytes each.
    ///
    /// Returns `true` if the text on the screen possibly changed.
    pub fn read(&mut self, pairs: &[u8]) -> bool {
        let mut changed = false;
        for &triplet in pairs.as_chunks::<3>().0 {
            changed |= self.push(triplet);
        }
        changed
    }

    /// Removes all captions and all data that is not decoded yet.
    ///
    /// Call it after a seek.
    pub fn clear(&mut self) {
        self.packet.clear();
        self.size = 0;
        self.service = Service::default();
    }

    /// Reads one triplet: the flags and two bytes of data.
    ///
    /// Triplets that are not valid, and triplets of other captions, are
    /// ignored. Returns `true` if the text on the screen possibly changed.
    pub fn push(&mut self, [flags, first, second]: [u8; 3]) -> bool {
        if flags & 0x04 == 0 {
            return false;
        }
        let mut changed = false;
        match flags & 0x03 {
            // A packet starts: its size, then the one before is done.
            3 => {
                changed = self.end();
                let code = usize::from(first & 0x3F);
                self.size = if code == 0 { 128 } else { code * 2 };
                self.packet.push(first);
            }
            2 if self.size > 0 => self.packet.push(first),
            _ => return false,
        }
        if self.packet.len() < self.size {
            self.packet.push(second);
        }
        if self.packet.len() >= self.size {
            changed |= self.end();
        }
        changed
    }

    /// The packet gathered read, and the next awaited; whether what shows
    /// may have changed.
    fn end(&mut self) -> bool {
        let changed = self.packet.len() > 1 && self.blocks();
        self.packet.clear();
        self.size = 0;
        changed
    }

    /// The service blocks of the packet gathered, after its header, its
    /// service's read; whether any was.
    fn blocks(&mut self) -> bool {
        let mut read = false;
        let mut rest = &self.packet[1..];
        while let [header, after @ ..] = rest {
            let (service, size) = (header >> 5, usize::from(header & 0x1F));
            // Padding.
            if service == 0 {
                break;
            }
            // An extended service's number follows.
            let after = if service == 7 {
                after.get(1..).unwrap_or_default()
            } else {
                after
            };
            // A block cut short, as much of it as came.
            let (block, next) = after.split_at(size.min(after.len()));
            if service == SERVICE {
                self.service.read(block);
                read = true;
            }
            rest = next;
        }
        read
    }

    /// Replaces the contents of `texts` with the text of each visible window.
    ///
    /// The window with the highest priority is last, so that it is drawn over
    /// the others.
    pub fn shown(&self, texts: &mut Vec<Text>) {
        texts.clear();
        let mut showing: Vec<&Window> = self
            .service
            .windows
            .iter()
            .flatten()
            .filter(|window| window.visible)
            .collect();
        // Priority 0 is the highest, drawn over the rest.
        showing.sort_by_key(|window| std::cmp::Reverse(window.priority));
        texts.extend(showing.iter().filter_map(|window| window.text(self.grid)));
    }
}

/// A service's state: its windows and the one written to.
#[derive(Debug, Default)]
struct Service {
    windows: [Option<Window>; WINDOWS],
    current: Option<usize>,
}

/// How many bytes follow each C1 command, from 0x80.
const C1_PARAMETERS: [usize; 32] = [
    0, 0, 0, 0, 0, 0, 0, 0, // CW0–CW7
    1, 1, 1, 1, 1, 1, 0, 0, // CLW DSW HDW TGW DLW DLY DLC RST
    2, 3, 2, 0, 0, 0, 0, 4, // SPA SPC SPL, reserved, SWA
    6, 6, 6, 6, 6, 6, 6, 6, // DF0–DF7
];

impl Service {
    /// A service block's codes read: text into the window written to,
    /// and commands.
    fn read(&mut self, block: &[u8]) {
        let mut at = 0;
        while let Some(&code) = block.get(at) {
            at += 1;
            match code {
                0x08 => self.window(Window::back),
                0x0C => self.window(Window::clear),
                0x0D => self.window(Window::carriage_return),
                0x0E => self.window(Window::clear_row),
                0x10 => {
                    let Some(&extended) = block.get(at) else {
                        return;
                    };
                    at += 1;
                    at += match extended {
                        0x00..=0x07 => 0,
                        0x08..=0x0F => 1,
                        0x10..=0x17 => 2,
                        0x18..=0x1F => 3,
                        0x20..=0x7F => {
                            self.put(g2(extended));
                            0
                        }
                        0x80..=0x87 => 4,
                        0x88..=0x8F => 5,
                        // Its length in its first byte's low five bits.
                        0x90..=0x9F => {
                            1 + block
                                .get(at)
                                .map_or(0, |&length| usize::from(length & 0x1F))
                        }
                        // Only the [CC] logo is defined.
                        0xA0..=0xFF => {
                            self.put(if extended == 0xA0 { '㏄' } else { '_' });
                            0
                        }
                    };
                }
                0x11..=0x17 => at += 1,
                // A character of 16 bits.
                0x18 => {
                    if let &[high, low] = block.get(at..at + 2).unwrap_or_default() {
                        let code = u32::from(u16::from_be_bytes([high, low]));
                        self.put(char::from_u32(code).unwrap_or('_'));
                    }
                    at += 2;
                }
                0x19..=0x1F => at += 2,
                0x7F => self.put('♪'),
                0x20..=0x7E | 0xA0..=0xFF => self.put(char::from(code)),
                0x80..=0x9F => {
                    let count = C1_PARAMETERS[usize::from(code - 0x80)];
                    let Some(parameters) = block.get(at..at + count) else {
                        return;
                    };
                    at += count;
                    self.command(code, parameters);
                }
                // NUL, ETX and the rest of C0.
                _ => {}
            }
        }
    }

    /// `change` made to the window written to, if there is one.
    fn window(&mut self, change: impl FnOnce(&mut Window)) {
        if let Some(window) = self
            .current
            .and_then(|current| self.windows[current].as_mut())
        {
            change(window);
        }
    }

    fn put(&mut self, c: char) {
        self.window(|window| window.put(c));
    }

    /// The windows a command's `mask` names that are defined.
    fn masked(&mut self, mask: u8) -> impl Iterator<Item = &mut Window> {
        self.windows
            .iter_mut()
            .enumerate()
            .filter(move |(id, _)| mask & (1 << id) != 0)
            .filter_map(|(_, window)| window.as_mut())
    }

    /// A C1 command and its `parameters`.
    fn command(&mut self, code: u8, parameters: &[u8]) {
        let each = |mask: u8| (0..WINDOWS).filter(move |id| mask & (1 << id) != 0);
        match (code, parameters) {
            (0x80..=0x87, _) => {
                let id = usize::from(code - 0x80);
                if self.windows[id].is_some() {
                    self.current = Some(id);
                }
            }
            (0x88, &[mask]) => {
                for window in self.masked(mask) {
                    window.clear();
                }
            }
            (0x89..=0x8B, &[mask]) => {
                for window in self.masked(mask) {
                    window.visible = match code {
                        0x89 => true,
                        0x8A => false,
                        _ => !window.visible,
                    };
                }
            }
            (0x8C, &[mask]) => {
                for id in each(mask) {
                    self.windows[id] = None;
                    if self.current == Some(id) {
                        self.current = None;
                    }
                }
            }
            (0x8F, _) => *self = Self::default(),
            (0x90, &[_, attributes]) => self.window(|window| {
                window.pen.italic = attributes & 0x80 != 0;
                window.pen.underline = attributes & 0x40 != 0;
            }),
            (0x91, &[foreground, background, _]) => self.window(|window| {
                window.pen.color = color(foreground);
                window.pen.background = color(background);
            }),
            (0x92, &[row, column]) => self.window(|window| {
                window.row = usize::from(row & 0x0F).min(window.rows - 1);
                window.column = usize::from(column & 0x3F).min(window.columns - 1);
            }),
            (0x97, &[_, _, layout, _]) => self.window(|window| {
                window.justify = layout & 0x03;
                window.wrap = layout & 0x40 != 0;
            }),
            (0x98..=0x9F, &[p0, p1, p2, p3, p4, p5]) => {
                let id = usize::from(code - 0x98);
                let window = self.windows[id].get_or_insert_with(Window::default);
                window.define([p0, p1, p2, p3, p4, p5]);
                self.current = Some(id);
            }
            // DLY and DLC, passed over: what's written shows at once.
            _ => {}
        }
    }
}

/// A G2 character: the spec's few, else an underscore.
fn g2(code: u8) -> char {
    match code {
        0x20 | 0x21 => ' ',
        0x25 => '…',
        0x2A => 'Š',
        0x2C => 'Œ',
        0x30 => '█',
        0x31 => '‘',
        0x32 => '’',
        0x33 => '“',
        0x34 => '”',
        0x35 => '•',
        0x39 => '™',
        0x3A => 'š',
        0x3C => 'œ',
        0x3D => '℠',
        0x3F => 'Ÿ',
        0x76 => '⅛',
        0x77 => '⅜',
        0x78 => '⅝',
        0x79 => '⅞',
        0x7A => '│',
        0x7B => '┐',
        0x7C => '└',
        0x7D => '─',
        0x7E => '┘',
        0x7F => '┌',
        _ => '_',
    }
}

/// A pen colour's byte: its opacity (solid, flashing, translucent or
/// transparent) and red, green and blue, two bits each; 0xRRGGBBAA, none
/// where it's transparent.
fn color(byte: u8) -> Option<u32> {
    let alpha = match byte >> 6 {
        3 => return None,
        2 => 0x80,
        _ => 0xFF,
    };
    let [r, g, b] = [4, 2, 0].map(|shift| u32::from((byte >> shift) & 0x03) * 0x55);
    Some(r << 24 | g << 16 | b << 8 | alpha)
}

/// How what's written with it looks: colours 0xRRGGBBAA.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pen {
    italic: bool,
    underline: bool,
    color: Option<u32>,
    background: Option<u32>,
}

/// The default pen's: white on black, both solid.
const WHITE: u32 = 0xFFFF_FFFF;
const BLACK: u32 = 0x0000_00FF;

impl Default for Pen {
    fn default() -> Self {
        Self {
            italic: false,
            underline: false,
            color: Some(WHITE),
            background: Some(BLACK),
        }
    }
}

impl Pen {
    /// A character's look: under file styles, colours but the default
    /// pen's, which Settings' stand for.
    fn style(self) -> Span {
        Span {
            italic: self.italic,
            underline: self.underline,
            color: self
                .color
                .filter(|&color| color != WHITE)
                .map(|color| color >> 8),
            background: self.background.filter(|&background| background != BLACK),
            ..Span::default()
        }
    }
}

/// A window's character, as it's written.
type Cell = (char, Pen);

#[derive(Debug)]
struct Window {
    visible: bool,
    priority: u8,
    /// Whether its anchor is a share of the way, not on the grid.
    relative: bool,
    /// Where it's anchored, down and across, and which of its points is
    /// there: 0 to 8, its top left, top, top right, left, middle, right,
    /// bottom left, bottom and bottom right.
    anchor: (u8, u8),
    point: u8,
    rows: usize,
    columns: usize,
    /// Its text's justification: left, right, centre or full.
    justify: u8,
    wrap: bool,
    pen: Pen,
    /// Where the pen is.
    row: usize,
    column: usize,
    /// Its rows of columns of characters, `None` where nothing is.
    cells: Vec<Option<Cell>>,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            visible: false,
            priority: 0,
            relative: false,
            anchor: (0, 0),
            point: 0,
            rows: 1,
            columns: 1,
            justify: 0,
            wrap: false,
            pen: Pen::default(),
            row: 0,
            column: 0,
            cells: Vec::new(),
        }
    }
}

impl Window {
    /// Defined, or defined again, as a DFx command's parameters say: what
    /// it has kept as far as it reaches, its styles set where they're
    /// given, or are its first.
    fn define(&mut self, [p0, p1, p2, p3, p4, p5]: [u8; 6]) {
        let first = self.cells.is_empty();
        self.priority = p0 & 0x07;
        self.visible = p0 & 0x20 != 0;
        self.relative = p1 & 0x80 != 0;
        self.anchor = (p1 & 0x7F, p2);
        self.point = (p3 >> 4).min(8);
        let (rows, columns) = (usize::from(p3 & 0x0F) + 1, usize::from(p4 & 0x3F) + 1);
        if (rows, columns) != (self.rows, self.columns) || first {
            let mut cells = vec![None; rows * columns];
            for row in 0..rows.min(self.rows) {
                for column in 0..columns.min(self.columns) {
                    cells[row * columns + column] = self
                        .cells
                        .get(row * self.columns + column)
                        .copied()
                        .flatten();
                }
            }
            self.cells = cells;
            (self.rows, self.columns) = (rows, columns);
            self.row = self.row.min(rows - 1);
            self.column = self.column.min(columns - 1);
        }
        let (window_style, pen_style) = ((p5 >> 3) & 0x07, p5 & 0x07);
        if window_style != 0 || first {
            // Styles 3 and 6 are centred, 4 to 6 wrap.
            let style = window_style.max(1);
            self.justify = if matches!(style, 3 | 6) { 2 } else { 0 };
            self.wrap = matches!(style, 4..=6);
        }
        // A style's background, black or none, is Settings'.
        if pen_style != 0 || first {
            self.pen = Pen::default();
        }
    }

    /// `c` written where the pen is, and the pen moved on; past the last
    /// column, on the next row if it wraps, else not written.
    fn put(&mut self, c: char) {
        if self.column >= self.columns {
            if !self.wrap {
                return;
            }
            self.carriage_return();
        }
        self.cells[self.row * self.columns + self.column] = Some((c, self.pen));
        self.column += 1;
    }

    /// The character before the pen erased, and the pen moved onto it.
    fn back(&mut self) {
        if self.column > 0 {
            self.column -= 1;
            self.cells[self.row * self.columns + self.column] = None;
        }
    }

    /// Its text erased, the pen at its start.
    fn clear(&mut self) {
        self.cells.fill(None);
        (self.row, self.column) = (0, 0);
    }

    /// The pen's row erased, the pen at its start.
    fn clear_row(&mut self) {
        let start = self.row * self.columns;
        self.cells[start..start + self.columns].fill(None);
        self.column = 0;
    }

    /// The pen at the start of the next row; past the last, its rows
    /// scrolled up a row.
    fn carriage_return(&mut self) {
        self.column = 0;
        if self.row + 1 < self.rows {
            self.row += 1;
        } else {
            self.cells.copy_within(self.columns.., 0);
            let last = self.cells.len() - self.columns;
            self.cells[last..].fill(None);
        }
    }

    /// Its rows as text, placed where it's anchored on a grid `grid`
    /// wide; none if it has nothing but spaces.
    fn text(&self, grid: usize) -> Option<Text> {
        let mut text = TextBuilder::with_capacity(self.cells.len());
        for (at, row) in self.cells.chunks(self.columns).enumerate() {
            if at > 0 {
                text.push('\n', self.pen.style());
            }
            for (c, pen) in row.iter().map(|cell| cell.unwrap_or((' ', self.pen))) {
                text.push(c, pen.style());
            }
        }
        let align = match self.justify {
            1 => Align::Right,
            2 => Align::Center,
            _ => Align::Left,
        };
        let mut text = text.finish((Placement::Bottom, align), None)?;
        text.cue_box = Some(self.place(grid, align));
        Some(text)
    }

    /// Its box on the picture, a grid `grid` wide on its safe title area.
    fn place(&self, grid: usize, align: Align) -> CueBox {
        let (down, across) = (f32::from(self.anchor.0), f32::from(self.anchor.1));
        let (down, across) = if self.relative {
            (down / 100.0, across / 100.0)
        } else {
            (down / GRID_DOWN, across / GRID_ACROSS[grid])
        };
        let on = |share: f32| SAFE + share.clamp(0.0, 1.0) * (1.0 - 2.0 * SAFE);
        let side = |point: u8| match point % 3 {
            0 => Anchor::Start,
            1 => Anchor::Center,
            _ => Anchor::End,
        };
        let width = (self.columns as f32 / GRID_COLUMNS[grid]).min(1.0) * (1.0 - 2.0 * SAFE);
        let left = on(across) - width * side(self.point).share();
        CueBox {
            line: Some(Line::Share {
                at: on(down),
                anchor: side(self.point / 3),
            }),
            across: Some((left.clamp(0.0, 1.0 - width), width)),
            align,
            region: None,
        }
    }
}

#[cfg(test)]
#[path = "tests/cea708.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/cea708_properties.rs"]
mod properties;
