//! Changes to the picture of a cast whose video is re-encoded.
//!
//! The changes are turns, mirroring, another aspect ratio, a crop, a gamma and
//! another color format in place of the label.
//! A frame is cropped before it is scaled, and turned after that. A table then
//! changes its brightness (luma). `pad` puts a frame into a larger one with
//! black borders.

use ::hdr::ColorFormat;
use ffmpeg::format::Pixel;
use ffmpeg::{ffi, frame};
use ffmpeg_next as ffmpeg;
use rayon::prelude::*;

/// The changes to a picture when the server re-encodes its video.
///
/// The aspect ratio and the mirroring apply to the decoded picture. The
/// picture is then turned, and cropped after that. The default changes
/// nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Adjustments {
    /// The number of quarter turns clockwise, from 0 to 3.
    ///
    /// The picture is mirrored before it is turned.
    pub turns: u8,
    /// Whether the picture is mirrored left to right, before it is turned.
    pub mirrored: bool,
    /// The aspect ratio of the picture before it is turned, as width divided
    /// by height.
    ///
    /// `None` keeps the aspect ratio of the source.
    pub aspect: Option<f64>,
    /// The aspect ratio to crop the turned picture to, as width divided by
    /// height.
    ///
    /// The server keeps the center of the picture. `None` crops nothing.
    pub crop: Option<f64>,
    /// The gamma that changes the brightness between black and white.
    ///
    /// The new signal is `signal^(1/gamma)`. A value above 1 makes the picture
    /// brighter, and 1 changes nothing. Black and white always stay the same.
    pub gamma: f64,
    /// The color format to read the video as, in place of what its label says.
    ///
    /// The re-encoded video has the label of this format, or is fitted to SDR
    /// from it. `None` keeps the label.
    pub colors: Option<ColorFormat>,
}

impl Default for Adjustments {
    /// Returns adjustments that change nothing.
    fn default() -> Self {
        Self {
            turns: 0,
            mirrored: false,
            aspect: None,
            crop: None,
            gamma: 1.0,
            colors: None,
        }
    }
}

impl Adjustments {
    /// On its side: width and height trade places.
    fn sideways(&self) -> bool {
        self.turns % 2 == 1
    }

    /// The size a decoded `width` × `height` picture shows at: at its
    /// aspect ratio, turned, and cropped.
    pub(crate) fn shown(&self, width: u32, height: u32) -> (f64, f64) {
        let (width, height) = self.turned(width, height);
        let (across, down) = self.kept(width, height);
        (width * across, height * down)
    }

    /// The size of a decoded `width` × `height` picture at its aspect
    /// ratio, turned.
    fn turned(&self, width: u32, height: u32) -> (f64, f64) {
        let (width, height) = (f64::from(width), f64::from(height));
        let width = self.aspect.map_or(width, |aspect| height * aspect);
        if self.sideways() {
            (height, width)
        } else {
            (width, height)
        }
    }

    /// The part of a turned `width` × `height` picture kept, across and
    /// down.
    fn kept(&self, width: f64, height: f64) -> (f64, f64) {
        match self.crop {
            Some(crop) if width / height > crop => (height * crop / width, 1.0),
            Some(crop) => (1.0, width / crop / height),
            None => (1.0, 1.0),
        }
    }

    /// What a decoded `width` × `height` picture keeps: how many pixels
    /// are cropped from its left, top, right and bottom, in even numbers
    /// for its chroma.
    pub(crate) fn cropped(&self, width: u32, height: u32) -> [u32; 4] {
        let (turned_width, turned_height) = self.turned(width, height);
        let (across, down) = self.kept(turned_width, turned_height);
        let (across, down) = if self.sideways() {
            (down, across)
        } else {
            (across, down)
        };
        let away = |size: u32, kept: f64| {
            let kept = (f64::from(size) * kept).round() as u32;
            // Half of what goes from either side, even.
            (size.saturating_sub(kept) / 4) * 2
        };
        let (side, top) = (away(width, across), away(height, down));
        [side, top, side, top]
    }

    /// Whether frames come out as they went in, but for their label.
    fn is_none(&self) -> bool {
        Self {
            colors: None,
            ..*self
        } == Self::default()
    }
}

/// Crop `frame` as `adjustments` say, in place: its planes start further
/// in and it is smaller. What went from its left, top, right and bottom,
/// in pixels.
pub(crate) fn crop(frame: &mut frame::Video, adjustments: &Adjustments) -> [u32; 4] {
    let cropped = adjustments.cropped(frame.width(), frame.height());
    let [left, top, right, bottom] = cropped;
    if left + top + right + bottom == 0 {
        return cropped;
    }
    // SAFETY: the frame is a decoded one of ours; cropping only moves its
    // planes' starts and shrinks its size, within what it has.
    unsafe {
        let raw = frame.as_mut_ptr();
        (*raw).crop_left = left as usize;
        (*raw).crop_top = top as usize;
        (*raw).crop_right = right as usize;
        (*raw).crop_bottom = bottom as usize;
        ffi::av_frame_apply_cropping(raw, ffi::AV_FRAME_CROP_UNALIGNED as i32);
    }
    cropped
}

/// The size to scale a frame to before it's turned into `width` ×
/// `height`.
pub(crate) fn before_turning(adjustments: &Adjustments, width: u32, height: u32) -> (u32, u32) {
    if adjustments.sideways() {
        (height, width)
    } else {
        (width, height)
    }
}

/// `frame`, NV12 or P010 at its scaled size, turned and mirrored as
/// `adjustments` say and its luma bent by their gamma.
pub(crate) fn finish(frame: frame::Video, adjustments: &Adjustments) -> frame::Video {
    if adjustments.is_none() {
        return frame;
    }
    let mut frame = if adjustments.turns == 0 && !adjustments.mirrored {
        frame
    } else {
        turn(&frame, adjustments.turns, adjustments.mirrored)
    };
    if adjustments.gamma != 1.0 {
        bend(&mut frame, adjustments.gamma);
    }
    frame
}

/// `frame`, NV12 or P010, in a frame of `size`, black around it, its
/// top left at `at`, in even numbers.
pub(crate) fn pad(frame: &frame::Video, size: (u32, u32), at: (u32, u32)) -> frame::Video {
    let mut padded = frame::Video::new(frame.format(), size.0, size.1);
    let ten_bit = frame.format() == Pixel::P010LE;
    let sample = if ten_bit { 2 } else { 1 };
    // Video range's black: luma's lowest code, chroma's middle one. Luma
    // a sample a pixel; chroma a pair of them for a pixel of half the size
    // each way.
    for (plane, scale, black) in [(0, 1, 16u16), (1, 2, 128)] {
        let (target, stride) =
            ffmpeg_safe::plane_mut(&mut padded, plane).expect("a frame made here, stored top down");
        if ten_bit {
            let code = (black << 2 << 6).to_le_bytes();
            for pair in target.as_chunks_mut::<2>().0 {
                *pair = code;
            }
        } else {
            target.fill(black as u8);
        }
        let (source, from_stride) =
            ffmpeg_safe::plane(frame, plane).expect("a frame made here, stored top down");
        let row = (frame.width() as usize).div_ceil(scale) * scale * sample;
        let left = at.0 as usize / scale * scale * sample;
        let top = at.1 as usize / scale;
        for (y, from) in source
            .chunks(from_stride)
            .take((frame.height() as usize).div_ceil(scale))
            .enumerate()
        {
            let start = (top + y) * stride + left;
            target[start..start + row].copy_from_slice(&from[..row]);
        }
    }
    // SAFETY: both frames are valid; what's copied is the source's
    // timestamps, colors and side data, which the frame made here lacks.
    unsafe { ffi::av_frame_copy_props(padded.as_mut_ptr(), frame.as_ptr()) };
    padded
}

/// `frame` turned `turns` quarter turns clockwise, after mirroring if
/// `mirrored`.
fn turn(frame: &frame::Video, turns: u8, mirrored: bool) -> frame::Video {
    let (width, height) = (frame.width(), frame.height());
    let (turned_width, turned_height) = if turns % 2 == 1 {
        (height, width)
    } else {
        (width, height)
    };
    let mut turned = frame::Video::new(frame.format(), turned_width, turned_height);
    let sample = if frame.format() == Pixel::P010LE {
        2
    } else {
        1
    };
    // Luma a sample a pixel; chroma a pair of them for a pixel of half
    // the size each way.
    for (plane, size, scale) in [(0, sample, 1), (1, sample * 2, 2)] {
        let (data, from_stride) =
            ffmpeg_safe::plane(frame, plane).expect("a frame made here, stored top down");
        let source = Plane {
            stride: from_stride,
            size: (
                (width as usize).div_ceil(scale),
                (height as usize).div_ceil(scale),
            ),
            pixel: size,
        };
        let (target, stride) =
            ffmpeg_safe::plane_mut(&mut turned, plane).expect("a frame made here, stored top down");
        turn_plane(data, &source, turns, mirrored, target, stride);
    }
    turned
}

/// How a plane's pixels lie: bytes a row, pixels across and down, and
/// bytes a pixel.
pub(crate) struct Plane {
    pub stride: usize,
    pub size: (usize, usize),
    pub pixel: usize,
}

/// The pixels of `source`, as `plane` says they lie, turned `turns`
/// quarter turns clockwise after mirroring if `mirrored`, into `target`,
/// `stride` bytes a row: rows in parallel.
pub(crate) fn turn_plane(
    source: &[u8],
    plane: &Plane,
    turns: u8,
    mirrored: bool,
    target: &mut [u8],
    stride: usize,
) {
    let (width, height) = plane.size;
    let pixel = plane.pixel;
    let turned_width = if turns % 2 == 1 { height } else { width };
    let turned_height = if turns % 2 == 1 { width } else { height };
    target
        .par_chunks_mut(stride)
        .take(turned_height)
        .enumerate()
        .for_each(|(y, row)| {
            for x in 0..turned_width {
                // Where the pixel came from, mirrored, before it was turned.
                let (from_x, from_y) = match turns % 4 {
                    0 => (x, y),
                    1 => (y, height - 1 - x),
                    2 => (width - 1 - x, height - 1 - y),
                    _ => (width - 1 - y, x),
                };
                let from_x = if mirrored { width - 1 - from_x } else { from_x };
                let at = from_y * plane.stride + from_x * pixel;
                row[x * pixel..(x + 1) * pixel].copy_from_slice(&source[at..at + pixel]);
            }
        });
}

/// Bend the luma of `frame`, NV12 or P010 in video range, by `gamma`.
fn bend(frame: &mut frame::Video, gamma: f64) {
    let (width, height) = (frame.width() as usize, frame.height() as usize);
    let ten_bit = frame.format() == Pixel::P010LE;
    let (luma, stride) =
        ffmpeg_safe::plane_mut(frame, 0).expect("a frame made here, stored top down");
    let rows = luma.par_chunks_mut(stride).take(height);
    if ten_bit {
        let table = table(64, 940, 1023, gamma);
        rows.for_each(|row| {
            for sample in row[..width * 2].as_chunks_mut::<2>().0 {
                let code = usize::from(u16::from_le_bytes(*sample) >> 6);
                *sample = (table[code] << 6).to_le_bytes();
            }
        });
    } else {
        let table = table(16, 235, 255, gamma);
        rows.for_each(|row| {
            for sample in &mut row[..width] {
                *sample = table[usize::from(*sample)] as u8;
            }
        });
    }
}

/// What gamma makes of each code up to `most`, with black at `black` and
/// white at `white`, which stay put: `signal^(1/gamma)`, the signal from
/// black to white. Codes past them bend the same way.
pub(crate) fn table(black: u16, white: u16, most: u16, gamma: f64) -> Vec<u16> {
    let range = f64::from(white - black);
    (0..=most)
        .map(|code| {
            let signal = (f64::from(code) - f64::from(black)) / range;
            let bent = signal.signum() * signal.abs().powf(1.0 / gamma);
            (f64::from(black) + bent * range)
                .round()
                .clamp(0.0, f64::from(most)) as u16
        })
        .collect()
}

#[cfg(test)]
#[path = "tests/adjust.rs"]
mod tests;
