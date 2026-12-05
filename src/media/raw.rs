//! ProRes RAW, developed. Its pictures are a camera sensor's, linear, a
//! color a pixel in a Bayer mosaic, as FFmpeg decodes them, each frame's
//! side data saying how they become light (`sys::RawColorParams`): the
//! sensor's black and white, a white balance, a matrix to CIE XYZ and the
//! headroom the camera kept for highlights (its gain). Developed here, on
//! the CPU, into the 10-bit 4:2:0 BT.2020 PQ pictures HDR video already
//! is, which every path shows: the scene's white at BT.2408's 203 nits,
//! highlights kept up to the camera's peak, which each frame's MaxCLL
//! says.

use anyhow::{Context as _, Result, ensure};
use ffmpeg::format::Pixel;
use ffmpeg::util::color;
use ffmpeg::{ffi, frame};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::sys;
use rayon::prelude::*;
use serde::Serialize;

use ::hdr::{BT2020_LUMA, PQ_PEAK_NITS, REFERENCE_WHITE_NITS, Tables};

use super::hdr::attach_peak;
use super::{hwaccel, picture};

/// CIE 1931 XYZ, relative to D65, to BT.2020's linear RGB.
const XYZ_TO_BT2020: [[f64; 3]; 3] = [
    [1.716_651_188, -0.355_670_784, -0.253_366_281],
    [-0.666_684_352, 1.616_481_237, 0.015_768_546],
    [0.017_639_857, -0.042_770_613, 0.942_103_121],
];

/// What ProRes RAW is developed into: 10-bit 4:2:0 BT.2020 PQ, video
/// range.
const FORMAT: Pixel = Pixel::YUV420P10LE;
const PRIMARIES: color::Primaries = color::Primaries::BT2020;
const TRANSFER: color::TransferCharacteristic = color::TransferCharacteristic::SMPTE2084;
const MATRIX: color::Space = color::Space::BT2020NCL;
const RANGE: color::Range = color::Range::MPEG;

/// The pictures a frame of ProRes RAW develops into, as `plays info` and
/// the console say them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Developed {
    /// Its size, cropped as its camera says.
    pub width: u32,
    pub height: u32,
    pub pixel_format: &'static str,
    pub bit_depth: u32,
    /// The Y'CbCr matrix, primaries and transfer, as FFmpeg names them.
    pub matrix: &'static str,
    pub primaries: &'static str,
    pub transfer: &'static str,
    pub range: &'static str,
    pub hdr: &'static str,
    /// The camera's peak, in nits, as each frame's MaxCLL says.
    pub max_cll: u32,
}

impl Developed {
    /// What `frame`, if it's ProRes RAW and its numbers and crop make a
    /// picture, develops into.
    pub fn of(frame: &frame::Video) -> Option<Self> {
        Self::by(frame, &Development::of(frame)?)
    }

    fn by(raw: &frame::Video, development: &Development) -> Option<Self> {
        let window = Window::of(raw)?;
        let name = |name: Option<&'static str>| name.unwrap_or_default();
        Some(Self {
            width: window.width as u32,
            height: window.height as u32,
            pixel_format: FORMAT.descriptor().map(|format| format.name())?,
            bit_depth: 10,
            matrix: name(MATRIX.name()),
            primaries: name(PRIMARIES.name()),
            transfer: name(TRANSFER.name()),
            range: "limited",
            hdr: "HDR10",
            max_cll: development.peak_nits().round() as u32,
        })
    }
}

/// How a frame's sensor samples become light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Development {
    /// The sensor's black, as a 16-bit sample.
    black: f32,
    /// What a red, green or blue sample above black is multiplied by to be
    /// a part of white, white balanced.
    scales: [f32; 3],
    /// From the camera's RGB, white balanced, to BT.2020's linear light,
    /// a part of PQ's peak.
    matrix: [[f32; 3]; 3],
}

impl Development {
    /// `frame`'s, if it's ProRes RAW's and its numbers make one.
    pub fn of(frame: &frame::Video) -> Option<Self> {
        let params = ffmpeg_safe::frame::<sys::RawColorParams>(frame)?;
        if params.type_ != sys::RAW_COLOR_PARAMS_PRORES_RAW {
            return None;
        }
        let prores = &params.codec;
        let black = ratio(params.black_level)? * 65535.0;
        let white = ratio(params.white_level)? * 65535.0;
        let [red, blue, gain] = [prores.wb_red, prores.wb_blue, prores.gain].map(ratio);
        let [red, blue, gain] = [red?, blue?, gain?];
        if white <= black || [red, blue, gain].iter().any(|&factor| factor <= 0.0) {
            return None;
        }
        let mut camera = [[0.0; 3]; 3];
        for (into, row) in camera.iter_mut().zip(&prores.color_matrix) {
            for (into, &value) in into.iter_mut().zip(row) {
                *into = ratio(value)?;
            }
        }
        // Scene white, 1 from the matrix and gain, at reference white.
        let light = gain * f64::from(REFERENCE_WHITE_NITS) / f64::from(PQ_PEAK_NITS);
        let matrix = std::array::from_fn(|row| {
            std::array::from_fn(|column| {
                let sum: f64 = (0..3)
                    .map(|k| XYZ_TO_BT2020[row][k] * camera[k][column])
                    .sum();
                (sum * light) as f32
            })
        });
        let scale = 1.0 / (white - black);
        Some(Self {
            black: black as f32,
            scales: [red * scale, scale, blue * scale].map(|scale| scale as f32),
            matrix,
        })
    }

    /// The brightest the camera gets, in nits: white's brightest part, as
    /// bright as a sample of each color clipped at white makes it.
    pub fn peak_nits(&self) -> f32 {
        let brightest = self
            .matrix
            .iter()
            .map(|row| row.iter().sum::<f32>())
            .fold(0.0, f32::max);
        (brightest * PQ_PEAK_NITS).min(PQ_PEAK_NITS)
    }
}

/// `rational` as a number, if it's one.
fn ratio(rational: ffi::AVRational) -> Option<f64> {
    let value = f64::from(rational.num) / f64::from(rational.den);
    value.is_finite().then_some(value)
}

/// Develops frames of ProRes RAW, keeping what it develops them into from
/// one to the next.
pub struct Developer {
    /// The pictures developed last, written over where nothing else holds
    /// them still.
    developed: frame::Video,
    /// A frame copied back from the GPU to develop.
    downloaded: frame::Video,
}

impl Default for Developer {
    fn default() -> Self {
        Self {
            developed: frame::Video::empty(),
            downloaded: frame::Video::empty(),
        }
    }
}

impl Developer {
    /// Make `frame`, if it's ProRes RAW, the picture it develops into: a
    /// reference to pictures this keeps, to write the next into once
    /// they're let go of. What it developed into, if it was RAW.
    pub fn develop(&mut self, frame: &mut frame::Video) -> Result<Option<Developed>> {
        let Some(development) = Development::of(frame) else {
            return Ok(None);
        };
        let raw = if hwaccel::is_hardware_frame(frame) {
            hwaccel::download(frame, &mut self.downloaded)?;
            &self.downloaded
        } else {
            &*frame
        };
        develop(raw, &development, &mut self.developed)?;
        let developed = Developed::by(raw, &development);
        // SAFETY: both frames are valid; the one made blank takes another
        // reference to the developed pictures, and their properties.
        unsafe {
            ffi::av_frame_unref(frame.as_mut_ptr());
            let referred = ffi::av_frame_ref(frame.as_mut_ptr(), self.developed.as_ptr());
            ensure!(referred >= 0, "no memory for a developed frame");
        }
        Ok(developed)
    }
}

/// Develop `raw`, a mosaic of 16-bit RGGB samples, by `development`, into
/// `into`: the part its crop leaves, 10-bit 4:2:0 BT.2020 PQ, with `raw`'s
/// timestamps and the camera's peak as its MaxCLL. `into` keeps its
/// pictures where nothing else holds them.
pub fn develop(
    raw: &frame::Video,
    development: &Development,
    into: &mut frame::Video,
) -> Result<()> {
    ensure!(
        raw.format() == Pixel::BAYER_RGGB16LE,
        "ProRes RAW's pictures are {:?}, not RGGB's 16-bit mosaic",
        raw.format()
    );
    let window = Window::of(raw).context("ProRes RAW's crop leaves no picture")?;
    let (data, stride) = ffmpeg_safe::plane(raw, 0).context("ProRes RAW has no pictures")?;
    let mosaic = Mosaic {
        data,
        stride,
        width: raw.width() as usize,
        height: raw.height() as usize,
    };
    made_for(into, raw, &window, development)?;
    let [(luma, luma_stride), (blue, chroma_stride), (red, _)] =
        ffmpeg_safe::planes_mut::<3>(into).context("the frame made for it has no planes")?;
    // Bands of pairs of rows, a few a thread, each band's pairs in turn,
    // reading each row of the mosaic once.
    picture::in_pool(|| {
        let bands = 4 * rayon::current_num_threads();
        let band = window.height.div_ceil(2).div_ceil(bands).max(1);
        luma.par_chunks_mut(2 * luma_stride * band)
            .zip(blue.par_chunks_mut(chroma_stride * band))
            .zip(red.par_chunks_mut(chroma_stride * band))
            .enumerate()
            .for_each(|(index, ((luma, blue), red))| {
                let mut rows = Rows::new(window.width);
                let pairs = luma
                    .chunks_mut(2 * luma_stride)
                    .zip(blue.chunks_mut(chroma_stride))
                    .zip(red.chunks_mut(chroma_stride));
                for (pair, ((luma, blue), red)) in pairs.enumerate() {
                    rows.develop(&mosaic, &window, development, index * band + pair);
                    rows.write(luma_stride, [luma, blue, red]);
                }
            });
    });
    Ok(())
}

/// Make `into` a frame to develop `raw`'s `window` into: its own pictures
/// kept where they're that size and nothing else holds them, its
/// properties `raw`'s, uncropped, tagged BT.2020 PQ, with the camera's peak
/// by `development`.
fn made_for(
    into: &mut frame::Video,
    raw: &frame::Video,
    window: &Window,
    development: &Development,
) -> Result<()> {
    let (width, height) = (window.width as u32, window.height as u32);
    // SAFETY: the frame is valid; whether its buffers are its alone is read.
    let alone = unsafe { ffi::av_frame_is_writable(into.as_mut_ptr()) } > 0;
    let fits = into.format() == FORMAT && (into.width(), into.height()) == (width, height);
    if !(alone && fits) {
        *into = frame::Video::new(FORMAT, width, height);
    }
    // SAFETY: both frames are valid. What `into` said of the last frame is
    // dropped first, as copying properties adds side data to what's
    // there; then `raw`'s, its RAW parameters dropped, as its pictures are
    // developed now, and its crop, as they're cropped.
    unsafe {
        let to = into.as_mut_ptr();
        ffi::av_frame_side_data_free(&mut (*to).side_data, &mut (*to).nb_side_data);
        ffi::av_dict_free(&mut (*to).metadata);
        ensure!(
            ffi::av_frame_copy_props(to, raw.as_ptr()) >= 0,
            "no memory for a developed frame's properties"
        );
        ffi::av_frame_remove_side_data(
            to,
            ffi::AVFrameSideDataType::AV_FRAME_DATA_RAW_COLOR_PARAMS,
        );
        ffi::av_frame_remove_side_data(
            to,
            ffi::AVFrameSideDataType::AV_FRAME_DATA_CONTENT_LIGHT_LEVEL,
        );
        (*to).crop_left = 0;
        (*to).crop_right = 0;
        (*to).crop_top = 0;
        (*to).crop_bottom = 0;
        // Each chroma sample is its 2×2 pixels' average.
        (*to).chroma_location = ffi::AVChromaLocation::AVCHROMA_LOC_CENTER;
    }
    into.set_color_primaries(PRIMARIES);
    into.set_color_transfer_characteristic(TRANSFER);
    into.set_color_space(MATRIX);
    into.set_color_range(RANGE);
    attach_peak(into, development.peak_nits())
}

/// The part of a mosaic its crop leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Window {
    left: usize,
    top: usize,
    width: usize,
    height: usize,
}

impl Window {
    /// `frame`'s, if its crop leaves any.
    fn of(frame: &frame::Video) -> Option<Self> {
        // SAFETY: the frame is valid while borrowed; its crop, four
        // numbers, read.
        let [left, right, top, bottom] = unsafe {
            let raw = frame.as_ptr();
            [
                (*raw).crop_left,
                (*raw).crop_right,
                (*raw).crop_top,
                (*raw).crop_bottom,
            ]
        };
        let width = (frame.width() as usize).checked_sub(left.checked_add(right)?)?;
        let height = (frame.height() as usize).checked_sub(top.checked_add(bottom)?)?;
        (width > 0 && height > 0).then_some(Self {
            left,
            top,
            width,
            height,
        })
    }
}

/// A Bayer mosaic of 16-bit little-endian samples, red's at its top left.
struct Mosaic<'a> {
    data: &'a [u8],
    stride: usize,
    width: usize,
    height: usize,
}

impl Mosaic<'_> {
    /// Row `y`'s samples from column `left` − 2 to `left` + `out.len()` −
    /// 3, each a part of white, white balanced and clipped to it, the
    /// columns beyond the mosaic's mirrored into it.
    fn fill(&self, y: usize, left: usize, development: &Development, out: &mut [f32]) {
        let row = &self.data[y * self.stride..];
        let [red, green, blue] = development.scales;
        // Even rows alternate red and green, odd ones green and blue.
        let scales = if y.is_multiple_of(2) {
            [red, green]
        } else {
            [green, blue]
        };
        for (column, out) in out.iter_mut().enumerate() {
            let x = mirror((left + column) as isize - 2, self.width);
            let sample = u16::from_le_bytes([row[2 * x], row[2 * x + 1]]);
            // Clipped after white balance, so that clipped highlights are
            // white, not pink.
            *out = ((f32::from(sample) - development.black) * scales[x % 2]).clamp(0.0, 1.0);
        }
    }
}

/// `place` in a row or column of `length`, mirrored into it about its
/// first and last: two over is two back, a color of a mosaic the same.
fn mirror(place: isize, length: usize) -> usize {
    let last = length as isize - 1;
    let mirrored = if place < 0 {
        -place
    } else if place > last {
        2 * last - place
    } else {
        place
    };
    mirrored.clamp(0, last.max(0)) as usize
}

/// What developing a pair of rows takes, kept from one to the next.
struct Rows {
    /// The six rows of samples the pair's 5×5 neighbourhoods read, each two
    /// wider each side, kept round: the slot of the first, two above the
    /// pair, follows.
    samples: Vec<f32>,
    first: usize,
    /// The pair whose rows of samples they are.
    pair: Option<usize>,
    /// The pair's PQ R'G'B'.
    signals: [Vec<[f32; 3]>; 2],
    /// How many rows of the pair the picture has: 2, or 1 at the bottom of
    /// one of an odd height.
    count: usize,
}

impl Rows {
    fn new(width: usize) -> Self {
        Self {
            samples: vec![0.0; 6 * (width + 4)],
            first: 0,
            pair: None,
            signals: [vec![[0.0; 3]; width], vec![[0.0; 3]; width]],
            count: 0,
        }
    }

    /// Develop the `pair`th pair of `window`'s rows.
    fn develop(
        &mut self,
        mosaic: &Mosaic,
        window: &Window,
        development: &Development,
        pair: usize,
    ) {
        let width = window.width + 4;
        let top = window.top + 2 * pair;
        // The pair after the last has four of its rows; the two below come
        // in place of the two above.
        let (first, kept) = match self.pair {
            Some(last) if last + 1 == pair => ((self.first + 2) % 6, 4),
            _ => (0, 0),
        };
        for row in kept..6 {
            let y = mirror((top + row) as isize - 2, mosaic.height);
            let slot = (first + row) % 6;
            mosaic.fill(
                y,
                window.left,
                development,
                &mut self.samples[slot * width..][..width],
            );
        }
        (self.first, self.pair) = (first, Some(pair));
        self.count = (window.height - 2 * pair).min(2);
        let tables = Tables::get();
        for (row, signals) in self.signals.iter_mut().take(self.count).enumerate() {
            let rows: [&[f32]; 5] = std::array::from_fn(|k| {
                let slot = (first + row + k) % 6;
                &self.samples[slot * width..][..width]
            });
            for (x, signal) in signals.iter_mut().enumerate() {
                // Its color by where it is in the mosaic, not the window.
                let site = Site::of(window.left + x, top + row);
                let camera = demosaic(rows, x + 2, site);
                *signal = development.matrix.map(|weights| {
                    let light =
                        weights[0] * camera[0] + weights[1] * camera[1] + weights[2] * camera[2];
                    // Light out of BT.2020's gamut, below none, is none.
                    tables.pq_signal(light * PQ_PEAK_NITS)
                });
            }
        }
    }

    /// Write the pair developed as 10-bit video-range Y'CbCr: its two rows
    /// of luma, `stride` bytes apart, and a row of each chroma, each
    /// sample its 2×2 pixels' average, or as many as there are.
    fn write(&self, stride: usize, [luma, blue, red]: [&mut [u8]; 3]) {
        let [kr, kg, kb] = BT2020_LUMA;
        let luma_of = |[r, g, b]: [f32; 3]| kr * r + kg * g + kb * b;
        for (row, signals) in self.signals.iter().take(self.count).enumerate() {
            let out = &mut luma[row * stride..];
            for (out, &signal) in out.as_chunks_mut::<2>().0.iter_mut().zip(signals) {
                *out = code(64.0 + 876.0 * luma_of(signal)).to_le_bytes();
            }
        }
        let pixels = self.signals[0].len();
        let reds = red.as_chunks_mut::<2>().0;
        for (column, (blue, red)) in blue
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(reds)
            .take(pixels.div_ceil(2))
            .enumerate()
        {
            let mut sum = [0.0; 3];
            let mut count = 0.0;
            for signals in &self.signals[..self.count] {
                for signal in &signals[2 * column..(2 * column + 2).min(pixels)] {
                    for (sum, value) in sum.iter_mut().zip(signal) {
                        *sum += value;
                    }
                    count += 1.0;
                }
            }
            let [r, g, b] = sum.map(|sum| sum / count);
            let y = luma_of([r, g, b]);
            let cb = (b - y) / (2.0 * (1.0 - kb));
            let cr = (r - y) / (2.0 * (1.0 - kr));
            *blue = code(512.0 + 896.0 * cb).to_le_bytes();
            *red = code(512.0 + 896.0 * cr).to_le_bytes();
        }
    }
}

/// A 10-bit code, rounded.
fn code(value: f32) -> u16 {
    value.round().clamp(0.0, 1023.0) as u16
}

/// Which color a pixel of an RGGB mosaic samples, and which its row's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Site {
    Red,
    /// Green in a row of red.
    GreenByRed,
    /// Green in a row of blue.
    GreenByBlue,
    Blue,
}

impl Site {
    fn of(x: usize, y: usize) -> Self {
        match (y % 2, x % 2) {
            (0, 0) => Self::Red,
            (0, _) => Self::GreenByRed,
            (_, 0) => Self::GreenByBlue,
            _ => Self::Blue,
        }
    }
}

/// The camera's RGB at `x` of the middle of five `rows` of samples, a
/// `site`, by Malvar, He and Cutler's linear filters (2004): its own
/// color's sample, the others' interpolated from its 5×5 neighbourhood,
/// corrected by how its own color changes there.
#[inline(always)]
fn demosaic(rows: [&[f32]; 5], x: usize, site: Site) -> [f32; 3] {
    let at = |dx: isize, dy: isize| rows[(2 + dy) as usize][(x as isize + dx) as usize];
    let own = at(0, 0);
    let (left, right, up, down) = (at(-1, 0), at(1, 0), at(0, -1), at(0, 1));
    let (left2, right2, up2, down2) = (at(-2, 0), at(2, 0), at(0, -2), at(0, 2));
    let corners = at(-1, -1) + at(1, -1) + at(-1, 1) + at(1, 1);
    let far = left2 + right2 + up2 + down2;
    // Green at red or blue, and blue at red or red at blue.
    let green = (4.0 * own + 2.0 * (left + right + up + down) - far) / 8.0;
    let across = (6.0 * own + 2.0 * corners - 1.5 * far) / 8.0;
    // At green: its row's other color, and its column's.
    let along_row =
        (5.0 * own + 4.0 * (left + right) - (left2 + right2) - corners + 0.5 * (up2 + down2)) / 8.0;
    let along_column =
        (5.0 * own + 4.0 * (up + down) - (up2 + down2) - corners + 0.5 * (left2 + right2)) / 8.0;
    match site {
        Site::Red => [own, green, across],
        Site::GreenByRed => [along_row, own, along_column],
        Site::GreenByBlue => [along_column, own, along_row],
        Site::Blue => [across, green, own],
    }
}

#[cfg(test)]
#[path = "tests/raw.rs"]
mod tests;
