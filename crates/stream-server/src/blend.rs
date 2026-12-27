//! Subtitles that the CPU draws and blends into frames.
//!
//! The images of a bitmap subtitle become patches, scaled and in the colors of
//! the frame. Text goes into tiles, which also become patches. The patches are
//! then blended into each NV12 or P010 frame.
//!
//! Casts on Linux use this module. On macOS the GPU does this work, and only
//! tests and benchmarks use this module.

use ffmpeg::format::Pixel;
use ffmpeg::frame;
use ffmpeg_next as ffmpeg;
use subtitles::typeset::Target;

use crate::overlay::{Coding, Image, Placed, Taps, placed};

/// What's drawn into a frame: each pixel of a box of the frame,
/// premultiplied, as `Coding::ycbcr` gives them, and the chroma samples it
/// covers, worked out from them once for every frame it's blended into.
#[derive(Debug, PartialEq)]
pub(crate) struct Patch {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<[f32; 4]>,
    /// Row by row of the frame's chroma from `y / 2`, each from `x / 2`:
    /// its blue and red differences, each with its opacity.
    chroma: Vec<[[f32; 2]; 2]>,
}

impl Patch {
    /// Creates a patch at a position in the frame.
    ///
    /// `pixels` has the pixels row by row, premultiplied, as `Coding::ycbcr`
    /// gives them.
    pub fn new(x: usize, y: usize, width: usize, height: usize, pixels: Vec<[f32; 4]>) -> Self {
        let mut patch = Self {
            x,
            y,
            width,
            height,
            pixels,
            chroma: Vec::new(),
        };
        patch.chroma = patch.chroma();
        patch
    }

    /// How many of the frame's chroma columns it covers.
    fn chroma_columns(&self) -> usize {
        if self.width == 0 {
            return 0;
        }
        (self.x + self.width - 1) / 2 + 1 - self.x / 2
    }

    /// Each chroma sample's blue and red differences and opacity: the
    /// average of the four pixels it goes with, those of them in the patch.
    fn chroma(&self) -> Vec<[[f32; 2]; 2]> {
        if self.width == 0 || self.height == 0 {
            return Vec::new();
        }
        let line = |y: usize| {
            let row = y.checked_sub(self.y).filter(|&row| row < self.height)?;
            self.pixels.get(row * self.width..(row + 1) * self.width)
        };
        // The `k`th column over the patch's columns `2k - lead` and the
        // one after.
        let columns = self.chroma_columns();
        let lead = self.x % 2;
        let rows = self.y / 2..=(self.y + self.height - 1) / 2;
        let mut chroma = Vec::with_capacity(columns * rows.clone().count());
        let sample = |[_, cb, cr, alpha]: [f32; 4]| [[cb, alpha], [cr, alpha]];
        for row in rows {
            let (top, bottom) = (line(2 * row), line(2 * row + 1));
            let average = |k: usize| {
                let mut sum = [0.0f32; 4];
                for (dx, pixels) in [(0, top), (1, top), (0, bottom), (1, bottom)] {
                    let pixel = (2 * k + dx).checked_sub(lead);
                    if let Some(pixel) = pixel.and_then(|at| pixels?.get(at)) {
                        for (sum, value) in sum.iter_mut().zip(pixel) {
                            *sum += value / 4.0;
                        }
                    }
                }
                sum
            };
            // Where all four are, two pixels of each row at once.
            let both = top.zip(bottom).map(|(top, bottom)| {
                (
                    top[lead..].as_chunks::<2>().0,
                    bottom[lead..].as_chunks::<2>().0,
                )
            });
            let middle = both.map_or(0..0, |(top, _)| lead..lead + top.len());
            chroma.extend((0..middle.start).map(|k| sample(average(k))));
            if let Some((top, bottom)) = both {
                chroma.extend(top.iter().zip(bottom).map(|(top, bottom)| {
                    let mut sum = [0.0f32; 4];
                    for pixel in [top[0], top[1], bottom[0], bottom[1]] {
                        for (sum, value) in sum.iter_mut().zip(pixel) {
                            *sum += value / 4.0;
                        }
                    }
                    sample(sum)
                }));
            }
            chroma.extend((middle.end..columns).map(|k| sample(average(k))));
        }
        chroma
    }
}

/// `image` as drawn into a frame of `size`, its `canvas` stretched over
/// the frame, or across the part of it `from` and `across` (in fractions
/// of its width) say.
pub(crate) fn patch(
    image: &Image,
    placement: ((u32, u32), [f64; 2]),
    size: (usize, usize),
    coding: &Coding,
) -> Option<Patch> {
    let Placed {
        left,
        top,
        columns,
        rows,
    } = placed(image, placement, size)?;
    let colors = image.colors(coding);
    // Across, a row of the image as the rows down first take it, kept
    // while they do: as many rows as one of them takes from, each in a
    // place of its own.
    let width = columns.len();
    let kept = rows.reach();
    let mut across = vec![[0.0f32; 4]; kept * width];
    let mut held = vec![usize::MAX; kept];
    let mut pixels = Vec::with_capacity(rows.len() * width);
    for taps in rows.iter() {
        let start = pixels.len();
        for &(source, weight) in taps.iter().filter(|&&(_, weight)| weight > 0.0) {
            let place = source % kept;
            let row = &mut across[place * width..(place + 1) * width];
            if held[place] != source {
                held[place] = source;
                let line = &image.indices[source * image.width..(source + 1) * image.width];
                match columns.count {
                    1 => mix_across(row, line, &colors, columns.taps.as_chunks::<1>().0),
                    2 => mix_across(row, line, &colors, columns.taps.as_chunks::<2>().0),
                    3 => mix_across(row, line, &colors, columns.taps.as_chunks::<3>().0),
                    _ => mix_across(row, line, &colors, columns.iter()),
                }
            }
            // Down, each tap in turn, the first onto nothing.
            if pixels.len() == start {
                let first = row
                    .iter()
                    .map(|pixel| pixel.map(|value| 0.0 + value * weight));
                pixels.extend(first);
            } else {
                for (out, pixel) in pixels[start..].iter_mut().zip(&*row) {
                    for (sum, value) in out.iter_mut().zip(pixel) {
                        *sum += value * weight;
                    }
                }
            }
        }
        pixels.resize(start + width, [0.0; 4]);
    }
    Some(Patch::new(left, top, width, rows.len(), pixels))
}

/// Each of `row`'s pixels, the image's `line` as `taps` take it across,
/// each in turn.
fn mix_across<'a, T: AsRef<[(usize, f32)]> + ?Sized + 'a>(
    row: &mut [[f32; 4]],
    line: &[u8],
    colors: &[[f32; 4]; 256],
    taps: impl IntoIterator<Item = &'a T>,
) {
    for (pixel, taps) in row.iter_mut().zip(taps) {
        let mut sum = [0.0f32; 4];
        for &(source, weight) in taps.as_ref() {
            let color = colors[usize::from(line[source])];
            for (sum, value) in sum.iter_mut().zip(color) {
                *sum += value * weight;
            }
        }
        *pixel = sum;
    }
}

impl Taps {
    /// Each frame pixel's taps.
    fn iter(&self) -> std::slice::ChunksExact<'_, (usize, f32)> {
        self.taps.chunks_exact(self.count)
    }

    /// How many of the image's pixels a frame pixel takes from, from the
    /// first it takes to the last; one at least.
    fn reach(&self) -> usize {
        let reach = |taps: &[(usize, f32)]| Some(taps.last()?.0 - taps.first()?.0 + 1);
        self.iter().filter_map(reach).max().unwrap_or(1)
    }
}

/// Whether `frame` is P010 rather than NV12; neither, it's drawn into not
/// at all.
pub(crate) fn ten_bit(frame: &frame::Video) -> Option<bool> {
    match frame.format() {
        Pixel::NV12 => Some(false),
        Pixel::P010LE => Some(true),
        _ => None,
    }
}

/// Blend `patches` into `frame`, NV12 or P010. On x86_64, built for
/// SSE2, it's built for AVX2 too, and runs so where the CPU has it.
pub(crate) fn blend(frame: &mut frame::Video, patches: &[Patch]) {
    let Some(ten_bit) = ten_bit(frame) else {
        return;
    };
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: the CPU has AVX2.
        return unsafe { blend_avx2(frame, patches, ten_bit) };
    }
    blend_as_built(frame, patches, ten_bit);
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn blend_avx2(frame: &mut frame::Video, patches: &[Patch], ten_bit: bool) {
    blend_as_built(frame, patches, ten_bit);
}

#[inline(always)]
fn blend_as_built(frame: &mut frame::Video, patches: &[Patch], ten_bit: bool) {
    let (luma, stride) =
        ffmpeg_safe::plane_mut(frame, 0).expect("a frame made here, stored top down");
    for patch in patches {
        blend_luma(luma, stride, patch, ten_bit);
    }
    let (chroma, stride) =
        ffmpeg_safe::plane_mut(frame, 1).expect("a frame made here, stored top down");
    for patch in patches {
        blend_chroma(chroma, stride, patch, ten_bit);
    }
}

/// Limited range's levels: black and luma's span, chroma's middle and
/// span, and the most a sample holds.
struct Levels {
    black: f32,
    luma: f32,
    middle: f32,
    chroma: f32,
    most: f32,
}

/// How deep a plane's samples are: NV12's bytes, or P010's 16 bits with
/// the value in the top ten.
trait Depth {
    type Sample: Copy;
    const LEVELS: Levels;

    /// A plane's bytes as its samples, as many as they hold whole.
    fn samples(bytes: &mut [u8]) -> &mut [Self::Sample];

    fn read(sample: Self::Sample) -> f32;

    /// `value` rounded, as much as a sample holds at most.
    fn write(value: f32) -> Self::Sample;
}

struct Eight;

struct Ten;

impl Depth for Eight {
    type Sample = u8;
    const LEVELS: Levels = Levels {
        black: 16.0,
        luma: 219.0,
        middle: 128.0,
        chroma: 224.0,
        most: 255.0,
    };

    #[inline(always)]
    fn samples(bytes: &mut [u8]) -> &mut [u8] {
        bytes
    }

    #[inline(always)]
    fn read(sample: u8) -> f32 {
        f32::from(sample)
    }

    #[inline(always)]
    fn write(value: f32) -> u8 {
        value.round().clamp(0.0, Self::LEVELS.most) as u8
    }
}

impl Depth for Ten {
    type Sample = [u8; 2];
    const LEVELS: Levels = Levels {
        black: 64.0,
        luma: 876.0,
        middle: 512.0,
        chroma: 896.0,
        most: 1023.0,
    };

    #[inline(always)]
    fn samples(bytes: &mut [u8]) -> &mut [[u8; 2]] {
        bytes.as_chunks_mut().0
    }

    #[inline(always)]
    fn read(sample: [u8; 2]) -> f32 {
        f32::from(u16::from_le_bytes(sample) >> 6)
    }

    #[inline(always)]
    fn write(value: f32) -> [u8; 2] {
        ((value.round().clamp(0.0, Self::LEVELS.most) as u16) << 6).to_le_bytes()
    }
}

/// Blend `patch` into a frame's luma plane, `stride` bytes a row, P010's
/// if `ten_bit`, else NV12's.
#[inline(always)]
fn blend_luma(plane: &mut [u8], stride: usize, patch: &Patch, ten_bit: bool) {
    if ten_bit {
        luma::<Ten>(plane, stride, patch);
    } else {
        luma::<Eight>(plane, stride, patch);
    }
}

#[inline(always)]
fn luma<D: Depth>(plane: &mut [u8], stride: usize, patch: &Patch) {
    if patch.width == 0 {
        return;
    }
    let bytes = size_of::<D::Sample>();
    for (row, pixels) in patch.pixels.chunks(patch.width).enumerate() {
        // Each of the row's pixels over a sample, as many as the plane
        // holds whole.
        let start = (patch.y + row) * stride + patch.x * bytes;
        let Some(line) = plane.get_mut(start..) else {
            continue;
        };
        let long = (line.len() / bytes).min(pixels.len());
        let samples = D::samples(&mut line[..long * bytes]);
        for (sample, &[y, _, _, alpha]) in samples.iter_mut().zip(pixels) {
            blend_sample::<D>(sample, (D::LEVELS.black, D::LEVELS.luma), y, alpha);
        }
    }
}

/// Blend `patch` into a frame's chroma plane, `stride` bytes a row: blue
/// and red differences interleaved, each at half the size each way.
#[inline(always)]
fn blend_chroma(plane: &mut [u8], stride: usize, patch: &Patch, ten_bit: bool) {
    if ten_bit {
        chroma::<Ten>(plane, stride, patch);
    } else {
        chroma::<Eight>(plane, stride, patch);
    }
}

#[inline(always)]
fn chroma<D: Depth>(plane: &mut [u8], stride: usize, patch: &Patch) {
    let columns = patch.chroma_columns();
    if columns == 0 {
        return;
    }
    let bytes = size_of::<D::Sample>();
    for (row, values) in (patch.y / 2..).zip(patch.chroma.chunks(columns)) {
        // Each column's pair of samples, as many as the plane holds whole.
        let start = row * stride + patch.x / 2 * 2 * bytes;
        let Some(samples) = plane.get_mut(start..) else {
            continue;
        };
        let long = (samples.len() / (2 * bytes)).min(values.len());
        let samples = D::samples(&mut samples[..long * 2 * bytes]);
        for (sample, &[value, alpha]) in samples.iter_mut().zip(values.as_flattened()) {
            blend_sample::<D>(sample, (D::LEVELS.middle, D::LEVELS.chroma), value, alpha);
        }
    }
}

/// Blend `value`, premultiplied by `alpha`, into `sample`, its levels
/// `base` (where 0 is) and `span`.
#[inline(always)]
fn blend_sample<D: Depth>(
    sample: &mut D::Sample,
    (base, span): (f32, f32),
    value: f32,
    alpha: f32,
) {
    let over = base * alpha + span * value;
    let blended = D::write(D::read(*sample) * (1.0 - alpha) + over);
    // Not where nothing shows.
    *sample = if alpha <= 0.0 { *sample } else { blended };
}

impl Coding {
    /// Converts an sRGB color to the signal of the frames, see
    /// `Transfer::encode`.
    pub fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        self.transfer.encode(srgb.map(f64::from))
    }
}

/// How many pixels across and down a tile of drawn text is: even, as a
/// chroma sample is of two pixels each way.
const TILE: usize = 64;

/// Text drawn at a frame's size, in tiles `TILE` pixels square, each made
/// as it's first drawn into: premultiplied R'G'B' as the frame's transfer
/// has it, and opacity.
pub(crate) struct Tiles {
    size: (usize, usize),
    coding: Coding,
    /// Across, then down.
    tiles: Vec<Option<Box<[[f32; 4]]>>>,
}

impl Tiles {
    /// Creates empty tiles for frames of a size in pixels.
    pub fn new(size: (usize, usize), coding: Coding) -> Self {
        Self {
            size,
            coding,
            tiles: vec![None; size.0.div_ceil(TILE) * size.1.div_ceil(TILE)],
        }
    }

    /// Returns a patch for each tile that something was drawn into.
    pub fn patches(self) -> Vec<Patch> {
        let (frame_width, frame_height) = self.size;
        let across = frame_width.div_ceil(TILE);
        let coding = self.coding;
        self.tiles
            .into_iter()
            .enumerate()
            .filter_map(|(at, tile)| {
                let (x, y) = (at % across * TILE, at / across * TILE);
                let (width, height) = (TILE.min(frame_width - x), TILE.min(frame_height - y));
                // In the tile's own room: the frame's edge cuts some off.
                let pixels = tile?
                    .into_vec()
                    .into_iter()
                    .enumerate()
                    .filter(|(at, _)| at % TILE < width && at / TILE < height)
                    .map(|(_, pixel)| coding.ycbcr(pixel))
                    .collect();
                Some(Patch::new(x, y, width, height, pixels))
            })
            .collect()
    }
}

impl Target for Tiles {
    fn size(&self) -> (usize, usize) {
        self.size
    }

    fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        self.coding.signal(srgb)
    }

    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32) {
        self.blend_span(x, y, signal, &[alpha]);
    }

    fn blend_span(&mut self, x: usize, y: usize, signal: [f32; 3], alphas: &[f32]) {
        let (width, height) = self.size;
        if x >= width || y >= height {
            return;
        }
        let alphas = &alphas[..alphas.len().min(width - x)];
        let row = y / TILE * width.div_ceil(TILE);
        // A tile's row at a time, each tile made when something shows in it.
        let (mut from, mut alphas) = (x, alphas);
        while !alphas.is_empty() {
            let (these, rest) = alphas.split_at((TILE - from % TILE).min(alphas.len()));
            alphas = rest;
            let at = from;
            from += these.len();
            if these.iter().all(|&alpha| alpha <= 0.0) {
                continue;
            }
            let Some(tile) = self.tiles.get_mut(row + at / TILE) else {
                return;
            };
            let tile = tile.get_or_insert_with(|| vec![[0.0; 4]; TILE * TILE].into_boxed_slice());
            let start = y % TILE * TILE + at % TILE;
            let pixels = tile.get_mut(start..start + these.len()).unwrap_or_default();
            for (pixel, &alpha) in pixels.iter_mut().zip(these) {
                if alpha <= 0.0 {
                    continue;
                }
                let alpha = alpha.min(1.0);
                for (value, signal) in pixel.iter_mut().zip(signal) {
                    *value = signal * alpha + *value * (1.0 - alpha);
                }
                pixel[3] = alpha + pixel[3] * (1.0 - alpha);
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/blend.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/blend_properties.rs"]
mod properties;
