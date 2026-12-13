//! A picture shrunk to 16×9 grey cells, each the average of its part:
//! what the window's pictures and the clip's frames are compared by.

use std::ops::Range;

use serde::{Deserialize, Serialize};

/// Cells across.
pub const COLUMNS: usize = 16;
/// Cells down.
pub const ROWS: usize = 9;
/// Cells in all.
pub const CELLS: usize = COLUMNS * ROWS;
/// Pixels across and down a cell of what the clip's frames are shrunk to
/// first, each pixel its part's mean.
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
        Some(Self::averaged(rect, |y, xs| {
            let row = &pixels[y * stride..][xs.start * 4..xs.end * 4];
            (row.as_chunks::<4>().0.iter())
                .map(|&[b, g, r, _]| (u32::from(b) + 2 * u32::from(g) + u32::from(r)) / 4)
                .sum()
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
        Some(Self::averaged(whole, |y, xs| {
            pixels[y * stride..][xs]
                .iter()
                .copied()
                .map(u32::from)
                .sum()
        }))
    }

    /// Each cell of `rect` the average grey of every pixel in it, by their
    /// middles, `grey` summing a row's pixels: as the clip's frames are
    /// averaged over their whole area. Some of a cell's pixels average
    /// otherwise where it's finely detailed, so a picture of one frame
    /// would look more like the next.
    fn averaged(rect: Rect, grey: impl Fn(usize, Range<usize>) -> u32) -> Self {
        let columns = spans(rect.x, rect.width, COLUMNS);
        let rows = spans(rect.y, rect.height, ROWS);
        let mut cells = [0; CELLS];
        for (row, ys) in rows.iter().enumerate() {
            let mut sums = [0_u64; COLUMNS];
            for y in ys.clone() {
                for (sum, xs) in sums.iter_mut().zip(&columns) {
                    *sum += u64::from(grey(y, xs.clone()));
                }
            }
            for (column, (sum, xs)) in sums.iter().zip(&columns).enumerate() {
                let count = (xs.len() * ys.len()) as u64;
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

/// The pixels in each of `cells` equal parts of `length` from `start`, by
/// their middles; where a part holds no pixel's middle, as one narrower
/// than a pixel may not, the pixel under its own.
fn spans(start: f64, length: f64, cells: usize) -> Vec<Range<usize>> {
    let at = |part: f64| start + length * part / cells as f64;
    (0..cells)
        .map(|cell| {
            let from = (at(cell as f64) - 0.5).ceil().max(0.0) as usize;
            let to = (at(cell as f64 + 1.0) - 0.5).ceil().max(0.0) as usize;
            if to > from {
                from..to
            } else {
                let under = at(cell as f64 + 0.5) as usize;
                under..under + 1
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "tests/thumb.rs"]
mod tests;
