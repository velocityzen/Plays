//! The development of ProRes RAW video on the CPU.
//!
//! ProRes RAW stores the linear samples of a camera sensor. Each pixel has
//! only one color, in a pattern that is called a Bayer mosaic. Each frame also
//! has the values that turn its samples into light:
//!
//! - The black level and the white level of the sensor.
//! - The white balance.
//! - A matrix to CIE XYZ, a color space that does not depend on a device.
//! - A gain, which is the room that the camera kept for highlights.
//!
//! This module develops each frame into a 10-bit 4:2:0 picture in BT.2020 with
//! the PQ transfer function, the usual form of HDR video. The white of the
//! scene becomes 203 nits, as BT.2408 recommends. Highlights stay up to the
//! peak of the camera, which is stored in the frame as MaxCLL. Highlights that
//! are brighter than white in only one or two colors keep their hue.

use anyhow::{Context as _, Result, ensure};
use ffmpeg::format::Pixel;
use ffmpeg::util::color;
use ffmpeg::{ffi, frame};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::sys;
use gpui::RAW_PARAMS_SIZE;
use rayon::prelude::*;
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};

use ::hdr::{BT2020_LUMA, PQ_PEAK_NITS, REFERENCE_WHITE_NITS, Tables};

use super::hdr::attach_peak;
use super::picture;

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

/// The properties of the pictures that a ProRes RAW frame is developed into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Developed {
    /// The width in pixels after the crop that the camera requests.
    pub width: u32,
    /// The height in pixels after the crop that the camera requests.
    pub height: u32,
    /// The pixel format, by its name in FFmpeg.
    pub pixel_format: &'static str,
    /// The number of bits in each sample.
    pub bit_depth: u32,
    /// The matrix that converts Y'CbCr to RGB, by its name in FFmpeg.
    pub matrix: &'static str,
    /// The color primaries, by their name in FFmpeg.
    pub primaries: &'static str,
    /// The transfer function, by its name in FFmpeg.
    pub transfer: &'static str,
    /// The range of the sample values, always "limited".
    pub range: &'static str,
    /// The HDR format, always "HDR10".
    pub hdr: &'static str,
    /// The peak brightness of the camera in nits, which each frame has as its
    /// MaxCLL.
    pub max_cll: u32,
}

impl Developed {
    /// Returns the properties of the pictures that `frame` is developed into.
    ///
    /// Returns `None` if the frame is not ProRes RAW, if its values are not
    /// valid, or if its crop leaves no picture.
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

/// The values that turn the sensor samples of a frame into light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Development {
    /// The sensor's black, as a 16-bit sample.
    black: f32,
    /// What a red, green or blue sample above black is multiplied by to be
    /// a part of white, white balanced.
    scales: [f32; 3],
    /// Each color's sensor white, white balanced, as a part of white: past
    /// it, the sensor says nothing of how bright the light is.
    clips: [f32; 3],
    /// From the camera's RGB, white balanced, to BT.2020's linear light,
    /// a part of PQ's peak.
    matrix: [[f32; 3]; 3],
    /// White's brightest part, as a part of PQ's peak: the brightest the
    /// camera gets, which no part of what it develops goes past.
    brightest: f32,
}

impl Development {
    /// Reads the values from `frame`. Returns `None` if the frame is not
    /// ProRes RAW, or if its values are not valid.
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
        let brightest = matrix
            .iter()
            .map(|row: &[f32; 3]| row.iter().sum::<f32>())
            .fold(0.0, f32::max)
            .min(1.0);
        Some(Self {
            black: black as f32,
            scales: [red * scale, scale, blue * scale].map(|scale| scale as f32),
            clips: [red, 1.0, blue].map(|clip| clip as f32),
            matrix,
            brightest,
        })
    }

    /// Returns the highest brightness that the camera can record, in nits.
    pub fn peak_nits(&self) -> f32 {
        self.brightest * PQ_PEAK_NITS
    }

    /// How the GPU develops `window` of a `width` x `height` mosaic as
    /// this does: the gpui fork's `RawParams`, packed, with the frame's
    /// `id`.
    fn gpu_params(
        &self,
        window: &Window,
        (width, height): (usize, usize),
        id: u64,
    ) -> [u8; RAW_PARAMS_SIZE] {
        let [red, green, blue] = self.scales;
        let [red_clip, green_clip, blue_clip] = self.clips;
        let floats = [
            self.matrix[0],
            self.matrix[1],
            self.matrix[2],
            [red, green, blue],
            [red_clip, green_clip, blue_clip],
        ];
        let lasts = [0.0, 0.0, 0.0, self.black, self.brightest];
        let words = floats
            .into_iter()
            .zip(lasts)
            .flat_map(|([a, b, c], last)| [a, b, c, last].map(f32::to_bits))
            .chain(
                [
                    window.left,
                    window.top,
                    window.width,
                    window.height,
                    width,
                    height,
                ]
                .map(|n| u32::try_from(n).unwrap_or(u32::MAX))
                .into_iter()
                .chain([id as u32, (id >> 32) as u32]),
            );
        let mut params = [0; RAW_PARAMS_SIZE];
        for (into, word) in params.as_chunks_mut::<4>().0.iter_mut().zip(words) {
            *into = word.to_le_bytes();
        }
        params
    }
}

/// The values that gpui needs to develop a ProRes RAW frame on the GPU.
#[derive(Clone, Copy, Debug)]
pub struct ForGpu {
    /// The parameters for the shader, packed as `RawParams` of the gpui fork.
    ///
    /// They contain an id that is unique in this process. gpui uses it to
    /// develop a frame only once, even if the frame is drawn many times.
    pub params: [u8; RAW_PARAMS_SIZE],
    /// The width and height of the developed picture in pixels, after the
    /// crop.
    pub size: (u32, u32),
    /// The highest brightness that the camera can record, in nits.
    pub peak_nits: f32,
    /// The properties of the developed picture. They are the same as for the
    /// development on the CPU.
    pub developed: Developed,
}

impl ForGpu {
    /// Reads the values from `frame`.
    ///
    /// Returns `None` if the frame is not a ProRes RAW mosaic in main memory.
    /// Also returns `None` if its values are not valid, or if its crop leaves
    /// no picture.
    pub fn of(frame: &frame::Video) -> Option<Self> {
        if frame.format() != Pixel::BAYER_RGGB16LE {
            return None;
        }
        let development = Development::of(frame)?;
        let window = Window::of(frame)?;
        let mosaic = (frame.width() as usize, frame.height() as usize);
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        Some(Self {
            params: development.gpu_params(&window, mosaic, id),
            size: (
                u32::try_from(window.width).ok()?,
                u32::try_from(window.height).ok()?,
            ),
            peak_nits: development.peak_nits(),
            developed: Developed::by(frame, &development)?,
        })
    }
}

/// A ProRes RAW frame as decoded, to develop on the CPU later.
///
/// The GPU develops the frame when it is drawn. This copy is for a screenshot.
pub struct Kept {
    frame: frame::Video,
    /// The width and height of the developed picture in pixels, after the
    /// crop.
    pub size: (u32, u32),
}

impl Kept {
    /// Keeps `frame`, with the size from `raw`. The samples are shared and not
    /// copied.
    ///
    /// # Errors
    ///
    /// Returns an error if there is not enough memory.
    pub fn of(frame: &frame::Video, raw: &ForGpu) -> Result<Self> {
        Ok(Self {
            frame: reference(frame)?,
            size: raw.size,
        })
    }

    /// Develops the frame on the CPU. The picture looks the same as on the
    /// GPU.
    ///
    /// # Errors
    ///
    /// Returns an error if the frame cannot be developed, or if there is not
    /// enough memory.
    pub fn developed(&self) -> Result<frame::Video> {
        let mut frame = reference(&self.frame)?;
        Developer::default().develop(&mut frame)?;
        Ok(frame)
    }
}

impl std::fmt::Debug for Kept {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kept")
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

/// Another reference to `frame`'s pictures, which aren't copied.
fn reference(frame: &frame::Video) -> Result<frame::Video> {
    let mut copy = frame::Video::empty();
    // SAFETY: both frames are valid, and the new one is blank.
    let referenced = unsafe { ffi::av_frame_ref(copy.as_mut_ptr(), frame.as_ptr()) };
    ensure!(
        referenced >= 0,
        "no memory for another reference to a frame"
    );
    Ok(copy)
}

/// `rational` as a number, if it's one.
fn ratio(rational: ffi::AVRational) -> Option<f64> {
    let value = f64::from(rational.num) / f64::from(rational.den);
    value.is_finite().then_some(value)
}

/// A developer for the ProRes RAW frames of one video.
///
/// Keep one for each video, so that the memory for the pictures is used again.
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
    /// Replaces `frame` with its developed picture, and returns the properties
    /// of the picture.
    ///
    /// Returns `None` and leaves the frame as it is if it is not ProRes RAW.
    /// The new frame shares its pixels with this developer. Drop it before the
    /// next call, so that the memory can be used again.
    ///
    /// # Errors
    ///
    /// Returns an error if the frame has an unexpected format, if its crop
    /// leaves no picture, or if it cannot be copied from the GPU. Also returns
    /// an error if there is not enough memory.
    pub fn develop(&mut self, frame: &mut frame::Video) -> Result<Option<Developed>> {
        let Some(development) = Development::of(frame) else {
            return Ok(None);
        };
        let raw = if decoders::is_hardware_frame(frame) {
            decoders::download(frame, &mut self.downloaded)?;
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

/// Develops the mosaic `raw` with `development`, and writes the picture to
/// `into`.
///
/// The mosaic has 16-bit samples in the order RGGB. The picture is 10-bit
/// 4:2:0 in BT.2020 PQ, without the part that the crop removes. It has the
/// timestamps of `raw`, and the peak of the camera as its MaxCLL. The memory
/// of `into` is used again if nothing else uses it and the size is the same.
///
/// # Errors
///
/// Returns an error if `raw` has another format, if its crop leaves no
/// picture, or if there is not enough memory.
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
    /// 3, each a part of white, white balanced, up to its color's sensor
    /// white, the columns beyond the mosaic's mirrored into it. Whether
    /// any is brighter than white.
    fn fill(&self, y: usize, left: usize, development: &Development, out: &mut [f32]) -> bool {
        let row = &self.data[y * self.stride..];
        let ([red, green, blue], [red_clip, green_clip, blue_clip]) =
            (development.scales, development.clips);
        // Even rows alternate red and green, odd ones green and blue.
        let (scales, clips) = if y.is_multiple_of(2) {
            ([red, green], [red_clip, green_clip])
        } else {
            ([green, blue], [green_clip, blue_clip])
        };
        let mut bright = false;
        for (column, out) in out.iter_mut().enumerate() {
            let x = mirror((left + column) as isize - 2, self.width);
            let sample = u16::from_le_bytes([row[2 * x], row[2 * x + 1]]);
            let value =
                ((f32::from(sample) - development.black) * scales[x % 2]).clamp(0.0, clips[x % 2]);
            bright |= value > 1.0;
            *out = value;
        }
        bright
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
    /// Whether each slot's row has a sample brighter than white, and if it
    /// has, at each pixel whether one is within two columns.
    bright: [bool; 6],
    reach: Vec<bool>,
    /// At each pixel of the row being developed, whether a sample of its
    /// 5×5 neighbourhood is brighter than white.
    near: Vec<bool>,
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
            bright: [false; 6],
            reach: vec![false; 6 * width],
            near: vec![false; width],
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
            let samples = &mut self.samples[slot * width..][..width];
            self.bright[slot] = mosaic.fill(y, window.left, development, samples);
            if self.bright[slot] {
                let reach = &mut self.reach[slot * window.width..][..window.width];
                for (reach, around) in reach.iter_mut().zip(samples.windows(5)) {
                    *reach = around.iter().any(|&sample| sample > 1.0);
                }
            }
        }
        (self.first, self.pair) = (first, Some(pair));
        self.count = (window.height - 2 * pair).min(2);
        let tables = Tables::get();
        for (row, signals) in self.signals.iter_mut().take(self.count).enumerate() {
            let rows: [&[f32]; 5] = std::array::from_fn(|k| {
                let slot = (first + row + k) % 6;
                &self.samples[slot * width..][..width]
            });
            // Its colors by where it is in the mosaic, not the window.
            let (left, y) = (window.left, top + row);
            let slots = (0..5).map(|k| (first + row + k) % 6);
            if slots.clone().any(|slot| self.bright[slot]) {
                self.near.fill(false);
                for slot in slots.filter(|&slot| self.bright[slot]) {
                    let reach = &self.reach[slot * window.width..][..window.width];
                    for (near, &reach) in self.near.iter_mut().zip(reach) {
                        *near |= reach;
                    }
                }
                let (near, clips) = (&self.near, development.clips);
                signal_row(signals, development, tables, |x| {
                    let site = Site::of(left + x, y);
                    if near[x] {
                        highlight(rows, x + 2, site, clips)
                    } else {
                        demosaic(rows, x + 2, site, |sample| sample)
                    }
                });
            } else {
                signal_row(signals, development, tables, |x| {
                    demosaic(rows, x + 2, Site::of(left + x, y), |sample| sample)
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

/// A row's PQ R'G'B', from the camera's RGB at each pixel `x`, as
/// `camera` has it, by `development`.
#[inline(always)]
fn signal_row(
    signals: &mut [[f32; 3]],
    development: &Development,
    tables: &Tables,
    camera: impl Fn(usize) -> [f32; 3],
) {
    for (x, signal) in signals.iter_mut().enumerate() {
        let camera = camera(x);
        *signal = development.matrix.map(|weights| {
            let light = weights[0] * camera[0] + weights[1] * camera[1] + weights[2] * camera[2];
            // Light out of BT.2020's gamut, below none, is none, and none
            // is brighter than the camera's peak, as MaxCLL says.
            tables.pq_signal(light.min(development.brightest) * PQ_PEAK_NITS)
        });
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

/// A color at this part of its sensor white or past it is taken as
/// clipped: demosaicing leaves a clipped patch's edge a little under.
const CLIPPED: f32 = 0.99;

/// The camera's RGB at `x` of the middle of five `rows` of samples, a
/// `site`, where some may be brighter than white: as bright and as
/// colorful as demosaicing them clipped at white makes it, so it's no
/// brighter than white, with the hue of the samples as they are, which
/// clipping would lose. A color the sensor clipped, by `clips`, says only
/// that it's at least that bright, so it's taken to be the pixel's
/// brightest: a highlight clipped in green turns white, not pink, and one
/// clipped in every color is white.
#[inline(always)]
fn highlight(rows: [&[f32]; 5], x: usize, site: Site, clips: [f32; 3]) -> [f32; 3] {
    let camera = demosaic(rows, x, site, |sample| sample);
    if past_white(rows, x) {
        rebuilt(rows, x, site, clips, camera)
    } else {
        camera
    }
}

/// As `highlight`, `camera` the pixel's RGB as its samples are, some past
/// white: few pixels, kept out of the way of the rest.
#[cold]
#[inline(never)]
fn rebuilt(rows: [&[f32]; 5], x: usize, site: Site, clips: [f32; 3], camera: [f32; 3]) -> [f32; 3] {
    let clipped = demosaic(rows, x, site, |sample| sample.min(1.0));
    let brightest = camera.into_iter().fold(0.0, f32::max);
    let hue = std::array::from_fn(|c| {
        if camera[c] >= CLIPPED * clips[c] {
            brightest
        } else {
            camera[c]
        }
    });
    with_hue(clipped, hue)
}

/// Whether any sample demosaicing `x` of the middle of five `rows` reads
/// is brighter than white.
#[inline(always)]
fn past_white(rows: [&[f32]; 5], x: usize) -> bool {
    let at = |dx: isize, dy: isize| rows[(2 + dy) as usize][(x as isize + dx) as usize];
    let read = [
        at(0, 0),
        at(-1, 0),
        at(1, 0),
        at(0, -1),
        at(0, 1),
        at(-2, 0),
        at(2, 0),
        at(0, -2),
        at(0, 2),
        at(-1, -1),
        at(1, -1),
        at(-1, 1),
        at(1, 1),
    ];
    read.into_iter().fold(0.0, f32::max) > 1.0
}

/// `color`, white at most, with `hue`'s hue: as bright as it is, its
/// colors' mean, and as colorful, how far they are from it, or as far as
/// keeps them between none and white, but in the direction `hue`'s are
/// from theirs; grey where `hue` has no color.
#[inline(always)]
fn with_hue(color: [f32; 3], hue: [f32; 3]) -> [f32; 3] {
    let mean = |[r, g, b]: [f32; 3]| (r + g + b) / 3.0;
    let length = |[r, g, b]: [f32; 3]| (r * r + g * g + b * b).sqrt();
    let bright = mean(color);
    // Only its direction counts, measured with its largest part 1: the
    // squares of a faint hue's parts are too small for f32 to keep.
    let most = hue.iter().fold(0.0_f32, |most, c| most.max(c.abs()));
    if most == 0.0 {
        return [bright; 3];
    }
    let hue = hue.map(|c| c / most);
    let from = mean(hue);
    let direction = hue.map(|c| c - from);
    // Rounding its mean leaves it a little along grey, which isn't a hue:
    // a grey's, magnified, would make it brighter or darker.
    let grey = mean(direction);
    let direction = direction.map(|d| d - grey);
    let along = length(direction);
    // Within what rounding its mean can leave, it's grey.
    if along <= 4.0 * f32::EPSILON {
        return [bright; 3];
    }
    let mut colorful = length(color.map(|c| c - bright)) / along;
    for d in direction {
        // How far it goes in each color before it's past white or below
        // none.
        let room = if d > 0.0 { 1.0 - bright } else { bright };
        if d.abs() * colorful > room {
            colorful = room / d.abs();
        }
    }
    direction.map(|d| bright + d * colorful)
}

/// The camera's RGB at `x` of the middle of five `rows` of samples, a
/// `site`, each sample as `read` has it, by Malvar, He and Cutler's linear
/// filters (2004): its own color's sample, the others' interpolated from
/// its 5×5 neighbourhood, corrected by how its own color changes there.
#[inline(always)]
fn demosaic(rows: [&[f32]; 5], x: usize, site: Site, read: impl Fn(f32) -> f32) -> [f32; 3] {
    let at = |dx: isize, dy: isize| read(rows[(2 + dy) as usize][(x as isize + dx) as usize]);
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
pub mod tests;
