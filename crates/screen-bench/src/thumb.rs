//! A picture shrunk to 16×9 grey cells, each the average of 16×16 samples
//! of its part: what the window's pictures and the clip's frames are
//! compared by.

use std::ops::Range;

use serde::{Deserialize, Serialize};

/// Cells across.
pub const COLUMNS: usize = 16;
/// Cells down.
pub const ROWS: usize = 9;
/// Cells in all.
pub const CELLS: usize = COLUMNS * ROWS;
/// Samples across and down a cell.
pub const SAMPLES: usize = 16;

/// The rows compared, the third to the seventh of nine: clear of what a
/// player draws over the top of its video (its window's buttons, a title,
/// a note of what a key did) and over the bottom (its controls, and the
/// time over the seek bar).
pub const COMPARED: Range<usize> = 2..7;
/// The cells compared.
pub const COMPARED_CELLS: usize = (COMPARED.end - COMPARED.start) * COLUMNS;

/// A part of a picture, in its pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    /// The biggest rect of `aspect` (width over height) that fits in
    /// `outer`, in its middle, as a player fits a video to its window.
    pub fn fitted(outer: Rect, aspect: f64) -> Rect {
        let (width, height) = if outer.width / outer.height > aspect {
            (outer.height * aspect, outer.height)
        } else {
            (outer.width, outer.width / aspect)
        };
        Rect {
            x: outer.x + (outer.width - width) / 2.0,
            y: outer.y + (outer.height - height) / 2.0,
            width,
            height,
        }
    }
}

/// A picture's grey cells, row by row.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Thumb(pub [u8; CELLS]);

impl Thumb {
    /// `rect` of a BGRA picture `width`×`height` whose rows start `stride`
    /// bytes apart, shrunk, its grey (B + 2G + R) / 4. None when `pixels`
    /// is too short for such a picture, or `rect` isn't inside it.
    pub fn of_bgra(
        pixels: &[u8],
        stride: usize,
        width: usize,
        height: usize,
        rect: Rect,
    ) -> Option<Self> {
        let fits = stride >= width * 4 && pixels.len() >= stride * height;
        let inside = rect.x >= 0.0
            && rect.y >= 0.0
            && rect.width > 0.0
            && rect.height > 0.0
            && rect.x + rect.width <= width as f64
            && rect.y + rect.height <= height as f64;
        if !(fits && inside) {
            return None;
        }
        Some(Self::sampled(rect, |x, y| {
            let at = y * stride + x * 4;
            (u32::from(pixels[at]) + 2 * u32::from(pixels[at + 1]) + u32::from(pixels[at + 2])) / 4
        }))
    }

    /// A grey picture `width`×`height` whose rows start `stride` bytes
    /// apart, shrunk whole. None when `pixels` is too short for it.
    pub fn of_grey(pixels: &[u8], stride: usize, width: usize, height: usize) -> Option<Self> {
        if width == 0
            || height == 0
            || stride < width
            || pixels.len() < stride * (height - 1) + width
        {
            return None;
        }
        let whole = Rect {
            x: 0.0,
            y: 0.0,
            width: width as f64,
            height: height as f64,
        };
        Some(Self::sampled(whole, |x, y| {
            u32::from(pixels[y * stride + x])
        }))
    }

    /// Each cell of `rect` the average of `grey` at its samples, which lie
    /// in the middle of a grid of `SAMPLES`×`SAMPLES` over the cell.
    fn sampled(rect: Rect, grey: impl Fn(usize, usize) -> u32) -> Self {
        let mut cells = [0; CELLS];
        let at = |start: f64, length: f64, cell: usize, cells: usize, sample: usize| {
            let part = (cell as f64 + (sample as f64 + 0.5) / SAMPLES as f64) / cells as f64;
            (start + length * part) as usize
        };
        for row in 0..ROWS {
            for column in 0..COLUMNS {
                let mut sum = 0;
                for sy in 0..SAMPLES {
                    let y = at(rect.y, rect.height, row, ROWS, sy);
                    for sx in 0..SAMPLES {
                        sum += grey(at(rect.x, rect.width, column, COLUMNS, sx), y);
                    }
                }
                let count = (SAMPLES * SAMPLES) as u32;
                cells[row * COLUMNS + column] = ((sum + count / 2) / count) as u8;
            }
        }
        Self(cells)
    }

    /// The cells compared, row by row.
    pub fn compared(&self) -> &[u8] {
        &self.0[COMPARED.start * COLUMNS..COMPARED.end * COLUMNS]
    }
}

#[cfg(test)]
#[path = "tests/thumb.rs"]
mod tests;
