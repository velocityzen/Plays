//! The tone detail of Dolby Vision on the CPU (US 9,961,237, equations 11 to
//! 14).
//!
//! A tone curve flattens local contrast, and tone detail adds a part of it
//! back. `Detail::ready` measures how far the curve of a shot lowers the
//! brightest channel of each pixel, in PQ. It then blurs these differences
//! over the whole picture. When a row is converted, it reads the blur at each
//! pixel, and at the pixels around it to find edges.
//!
//! If the frame has black bars, each pixel in a bar takes the difference of
//! the nearest pixel in the picture. The bars then do not change the blur at
//! the edges of the picture. The shader preludes do the same on the GPU.

use rayon::prelude::*;

use crate::{DETAIL_ACROSS, DETAIL_DOWN, DETAIL_EDGES};

/// A picture's differences, blurred, ready for its rows, or not.
#[derive(Default)]
pub(crate) struct Detail {
    width: usize,
    height: usize,
    /// The differences blurred across each row.
    across: Vec<f32>,
    /// Those blurred down each column too.
    blurred: Vec<f32>,
    /// Whether it's the picture's whose rows are being fitted.
    ready: bool,
}

impl Detail {
    /// Ready for a `width` × `height` picture: each row's differences, as
    /// `differences` writes them for the row `y`, blurred across its row,
    /// then down its column, the picture's edges held, as the shaders'
    /// `shot_detail_blur` blurs them. Outside `picture`, as `ShotFit`'s, a
    /// pixel takes the differences of the one nearest it inside, as the
    /// shaders' `shot_detail_held` holds them.
    pub(crate) fn ready(
        &mut self,
        width: usize,
        height: usize,
        picture: [f32; 4],
        differences: impl Fn(usize, &mut [f32]) + Sync,
    ) {
        self.ready = false;
        let Some(len) = width.checked_mul(height).filter(|&len| len > 0) else {
            return;
        };
        self.width = width;
        self.height = height;
        self.across.resize(len, 0.0);
        self.blurred.resize(len, 0.0);
        let [left, top, right, bottom] = held_within(picture, width, height);
        self.across.par_chunks_mut(width).enumerate().for_each_init(
            || vec![0.0; width],
            |row, (y, across)| {
                // Kept from the row before: a short row writes less.
                row.fill(0.0);
                differences(y.clamp(top, bottom - 1), row);
                let (first, last) = (row[left], row[right - 1]);
                row[..left].fill(first);
                row[right..].fill(last);
                blurred_across(row, across);
            },
        );
        let across = &self.across;
        self.blurred
            .par_chunks_mut(width)
            .enumerate()
            .for_each(|(y, out)| blurred_down(across, width, height, y, out));
        self.ready = true;
    }

    /// Not ready for any picture, until it's readied again.
    pub(crate) fn forget(&mut self) {
        self.ready = false;
    }

    /// The blur of the row `y` and the rows either side of it, the picture's
    /// edges held, if it's ready for a picture that has that row.
    pub(crate) fn rows(&self, y: usize) -> Option<DetailRows<'_>> {
        if !self.ready || y >= self.height {
            return None;
        }
        let row = |y: usize| &self.blurred[y * self.width..][..self.width];
        Some(DetailRows {
            up: row(y.saturating_sub(1)),
            here: row(y),
            down: row((y + 1).min(self.height - 1)),
        })
    }
}

/// A row's blur, and its neighbors' above and below.
#[derive(Clone, Copy)]
pub(crate) struct DetailRows<'a> {
    up: &'a [f32],
    here: &'a [f32],
    down: &'a [f32],
}

impl DetailRows<'_> {
    /// The blur at the pixel `x` of the row, and the share of tone detail
    /// it keeps there (`kept`); none past the row's end.
    #[inline(always)]
    pub(crate) fn at(&self, x: usize) -> [f32; 2] {
        let width = self.here.len();
        if x >= width {
            return [0.0; 2];
        }
        let (left, right) = (x.saturating_sub(1), (x + 1).min(width - 1));
        let around = [self.here[left], self.here[right], self.up[x], self.down[x]];
        [self.here[x], kept(around)]
    }
}

/// The pixels of a `width` × `height` picture, neither 0, that `picture`
/// (as `ShotFit::picture`) covers: its first column and row, then the
/// column and row past its last; the pixel edges nearest its, a pixel
/// at least.
pub(crate) fn held_within(picture: [f32; 4], width: usize, height: usize) -> [usize; 4] {
    let span = |from: f32, to: f32, side: usize| {
        let edge = |part: f32| ((part * side as f32).round().max(0.0) as usize).min(side);
        let first = edge(from).min(side - 1);
        (first, edge(to).max(first + 1))
    };
    let [left, top, right, bottom] = picture;
    let ((left, right), (top, bottom)) = (span(left, right, width), span(top, bottom, height));
    [left, top, right, bottom]
}

/// The share of tone detail a pixel keeps by the edge mask, from the blur
/// at the pixels to its left, right, top and bottom: none where the blur's
/// slopes, central differences, weighed by `DETAIL_EDGES`, reach 1; as the
/// shaders' `shot_detail`.
#[inline(always)]
pub(crate) fn kept([left, right, up, down]: [f32; 4]) -> f32 {
    let slopes = ((right - left).abs() + (down - up).abs()) / 2.0;
    1.0 - (slopes * DETAIL_EDGES).clamp(0.0, 1.0)
}

/// `row` blurred across by `DETAIL_ACROSS` into `out`, its ends held.
fn blurred_across(row: &[f32], out: &mut [f32]) {
    let last = row.len() - 1;
    for (x, out) in out.iter_mut().enumerate() {
        let mut sum = row[x] * DETAIL_ACROSS[0];
        for (k, weight) in DETAIL_ACROSS.iter().enumerate().skip(1) {
            sum += weight * (row[x.saturating_sub(k)] + row[(x + k).min(last)]);
        }
        *out = sum;
    }
}

/// The row `y` of `across`, `width` × `height`, blurred down by
/// `DETAIL_DOWN` into `out`, its top and bottom held.
fn blurred_down(across: &[f32], width: usize, height: usize, y: usize, out: &mut [f32]) {
    let row = |y: usize| &across[y * width..][..width];
    out.copy_from_slice(row(y));
    out.iter_mut().for_each(|v| *v *= DETAIL_DOWN[0]);
    for (k, &weight) in DETAIL_DOWN.iter().enumerate().skip(1) {
        let (above, below) = (row(y.saturating_sub(k)), row((y + k).min(height - 1)));
        for ((out, a), b) in out.iter_mut().zip(above).zip(below) {
            *out += weight * (a + b);
        }
    }
}

#[cfg(test)]
#[path = "tests/detail.rs"]
mod tests;
