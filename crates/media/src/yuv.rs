//! Video frames that go to gpui as Y'CbCr planes.
//!
//! Y'CbCr is the format of decoded video, with brightness and color in
//! separate planes. Linux uses this module, and macOS uses its own surfaces.
//! The CPU only copies the planes, or scales them if the frame is too large or
//! has pixels that are not square. The GPU converts the colors and tone maps
//! HDR when it draws the frame.

use std::sync::Arc;

use anyhow::{Context as _, Result, bail, ensure};
use ffmpeg::frame;
use ffmpeg::software::scaling;
use ffmpeg::util::format::Pixel;
use ffmpeg::util::{chroma, color};
use ffmpeg_next as ffmpeg;
use gpui::{YuvColor, YuvFrame, YuvLayout, YuvTransfer};

use super::decoder::output_size;
use super::details::matrix;
use super::raw::{ForGpu, Kept};
use super::{dovi, hdr, still};
use ffmpeg_safe::Colors;

/// A frame as planes that gpui can draw.
#[derive(Clone, Debug)]
pub struct YuvPicture {
    /// The planes, in the form that gpui draws.
    pub frame: YuvFrame,
    /// Whether the frame is HDR. This selects the gamma to draw it with.
    pub hdr: bool,
    /// The matrix, the primaries, the transfer function and the range of the
    /// samples in the planes.
    pub colors: Colors,
    /// The HDR10+ tone curve for the scene, if the frame has one.
    pub scene_curve: Option<hdr::SceneCurve>,
    /// The Dolby Vision tone curve for the shot, if the frame has one.
    pub shot_curve: Option<Arc<hdr::ShotCurve>>,
    /// The ProRes RAW frame, if the planes contain its sensor samples. gpui
    /// develops them, and this copy is for a screenshot.
    pub raw: Option<Arc<Kept>>,
}

impl YuvPicture {
    /// Returns the width and height in pixels. For ProRes RAW, this is the
    /// size of the developed picture.
    pub fn size(&self) -> (u32, u32) {
        self.raw.as_ref().map_or(self.frame.size(), |raw| raw.size)
    }

    /// Copies the planes into a frame with the same colors, for a screenshot.
    /// ProRes RAW is developed on the CPU.
    ///
    /// # Errors
    ///
    /// Returns an error if the planes do not match their format, or if ProRes
    /// RAW cannot be developed.
    pub fn read(&self) -> Result<frame::Video> {
        if let Some(raw) = &self.raw {
            return raw.developed();
        }
        let wide = self.frame.is_wide();
        let format = match (self.frame.layout(), wide) {
            (YuvLayout::Planar, false) => Pixel::YUV420P,
            (YuvLayout::SemiPlanar, false) => Pixel::NV12,
            (YuvLayout::Planar, true) => Pixel::YUV420P10LE,
            (YuvLayout::SemiPlanar, true) => Pixel::P010LE,
            (YuvLayout::Mosaic, _) => bail!("a mosaic without ProRes RAW's frame"),
        };
        let sample_bytes = if wide { 2 } else { 1 };
        let planes: Vec<(&[u8], usize)> = self
            .frame
            .planes()
            .iter()
            .zip(self.frame.plane_sizes())
            .map(|(plane, (width, _, channels))| {
                (plane.as_slice(), (width * channels) as usize * sample_bytes)
            })
            .collect();
        let mut frame = still::frame_of(format, self.size(), &planes, self.colors)?;
        if let Some(nits) = self.frame.color().peak_nits {
            hdr::attach_peak(&mut frame, nits)?;
        }
        if let Some(curve) = &self.scene_curve {
            hdr::attach_scene_curve(&mut frame, curve)?;
        }
        if let Some(curve) = &self.shot_curve {
            hdr::attach_shot_curve(&mut frame, curve)?;
        }
        Ok(frame)
    }
}

/// How the samples of the formats handed over as they are lie.
struct Samples {
    layout: YuvLayout,
    /// 16 bits a sample, rather than 8.
    wide: bool,
    /// Bits a sample's code has.
    depth: u32,
    /// What a sample reads as on the GPU, as a fraction of the largest its
    /// size holds, times this, is its code.
    to_code: f32,
}

fn samples(format: Pixel) -> Option<Samples> {
    let (layout, wide, depth, to_code) = match format {
        Pixel::YUV420P | Pixel::YUVJ420P => (YuvLayout::Planar, false, 8, 255.),
        Pixel::NV12 => (YuvLayout::SemiPlanar, false, 8, 255.),
        Pixel::YUV420P10LE => (YuvLayout::Planar, true, 10, 65535.),
        // P010's 10 bits are the top ones of each 16.
        Pixel::P010LE => (YuvLayout::SemiPlanar, true, 10, 65535. / 64.),
        _ => return None,
    };
    Some(Samples {
        layout,
        wide,
        depth,
        to_code,
    })
}

/// A converter from decoded frames to planes for gpui, which also scales them
/// if necessary.
///
/// Keep one for each video, so that its memory is used again.
#[derive(Default)]
pub struct YuvConverter {
    scaler: Option<YuvScaler>,
}

struct YuvScaler {
    key: (Pixel, u32, u32),
    context: scaling::Context,
    output: frame::Video,
}

impl YuvConverter {
    /// Converts `frame` at its display size, with a shorter side of at most
    /// `max_short_side` pixels.
    ///
    /// Returns `None` if gpui cannot draw the format of the frame, or if it is
    /// Dolby Vision that needs a color conversion of its own. Convert such a
    /// frame on the CPU. The inner result is an error if the frame cannot be
    /// scaled or its planes cannot be read.
    pub fn convert(
        &mut self,
        frame: &frame::Video,
        max_short_side: Option<u32>,
    ) -> Option<Result<YuvPicture>> {
        if dovi::reshaping(frame).is_some() {
            return None;
        }
        samples(frame.format())?;
        let size = output_size(
            frame.width(),
            frame.height(),
            frame.aspect_ratio(),
            max_short_side,
        );
        let at_size = size == (frame.width(), frame.height());
        if at_size && !ffmpeg_safe::bottom_up(frame) {
            return Some(planes(frame, frame, chroma_siting(frame)));
        }
        // swscale takes chroma to sit between luma samples, in the frames
        // it reads and in those it makes, but leaves it where it was in a
        // frame it only turns the right way up.
        let siting = if at_size {
            chroma_siting(frame)
        } else {
            [1., 1.]
        };
        Some(
            self.scaled(frame, size)
                .and_then(|scaled| planes(scaled, frame, siting)),
        )
    }

    /// `frame` at `size`, in a planar format of its depth. Its range stays
    /// as it is: swscale only changes it between `yuvj` formats and others.
    fn scaled(&mut self, frame: &frame::Video, size: (u32, u32)) -> Result<&frame::Video> {
        let format = match (frame.format(), samples(frame.format())) {
            (_, Some(Samples { depth: 10, .. })) => Pixel::YUV420P10LE,
            (Pixel::YUVJ420P, _) => Pixel::YUVJ420P,
            _ => Pixel::YUV420P,
        };
        let key = (frame.format(), frame.width(), frame.height());
        if self
            .scaler
            .as_ref()
            .is_none_or(|s| s.key != key || (s.output.width(), s.output.height()) != size)
        {
            let context = scaling::Context::get(
                key.0,
                key.1,
                key.2,
                format,
                size.0,
                size.1,
                scaling::Flags::BILINEAR,
            )
            .context("creating the frame scaler")?;
            self.scaler = Some(YuvScaler {
                key,
                context,
                output: frame::Video::empty(),
            });
        }
        let scaler = self.scaler.as_mut().expect("the scaler was just made");
        scaler.context.run(frame, &mut scaler.output)?;
        Ok(&scaler.output)
    }
}

/// `samples`' planes, copied row by row, with the colors `tags` says
/// (`samples` is `tags` scaled, or `tags` itself) and their chroma samples
/// where `chroma_siting` says.
fn planes(
    samples_frame: &frame::Video,
    tags: &frame::Video,
    chroma_siting: [f32; 2],
) -> Result<YuvPicture> {
    let format = samples(samples_frame.format()).context("not a format the GPU converts")?;
    let (width, height) = (samples_frame.width(), samples_frame.height());
    let sample_bytes = if format.wide { 2 } else { 1 };
    let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
    let sizes: &[(u32, u32, u32)] = match format.layout {
        YuvLayout::Planar => &[(width, height, 1), (cw, ch, 1), (cw, ch, 1)],
        YuvLayout::SemiPlanar => &[(width, height, 1), (cw, ch, 2)],
        YuvLayout::Mosaic => bail!("a mosaic isn't Y'CbCr"),
    };
    let planes = sizes
        .iter()
        .enumerate()
        .map(|(index, &(w, h, channels))| {
            let row = w as usize * channels as usize * sample_bytes;
            // One stored bottom up, swscale has turned the right way up.
            let (data, stride) =
                ffmpeg_safe::plane(samples_frame, index).context("a plane can't be read")?;
            let mut plane = Vec::with_capacity(row * h as usize);
            for y in 0..h as usize {
                plane.extend_from_slice(&data[y * stride..][..row]);
            }
            Ok(plane)
        })
        .collect::<Result<_>>()?;
    let transfer = hdr::Transfer::of(tags);
    let colors = Colors::of_frame(tags);
    let full_range = colors.range == color::Range::JPEG
        || tags.format() == Pixel::YUVJ420P
        || samples_frame.format() == Pixel::YUVJ420P;
    let color = YuvColor {
        ycbcr_to_rgb: ycbcr_to_rgb(
            matrix(colors.space, tags.height()).weights(),
            full_range,
            format.depth,
            format.to_code,
        ),
        to_srgb_primaries: to_srgb_primaries(hdr::Primaries::of(tags)),
        transfer: match transfer {
            None => YuvTransfer::Sdr,
            Some(hdr::Transfer::Pq) => YuvTransfer::Pq,
            Some(hdr::Transfer::Hlg) => YuvTransfer::Hlg,
        },
        peak_nits: hdr::peak_nits(tags),
        chroma_siting,
    };
    let frame = YuvFrame::new(width, height, format.layout, format.wide, planes, color)?;
    // As they were taken here, whatever size the planes are now.
    let range = if full_range {
        color::Range::JPEG
    } else {
        color::Range::MPEG
    };
    let space = match colors.space {
        color::Space::Unspecified if tags.height() >= 720 => color::Space::BT709,
        color::Space::Unspecified => color::Space::SMPTE170M,
        space => space,
    };
    Ok(YuvPicture {
        frame,
        hdr: transfer.is_some(),
        colors: Colors {
            range,
            space,
            ..colors
        },
        scene_curve: hdr::SceneCurve::of(tags),
        shot_curve: hdr::ShotCurve::of(tags).map(Arc::new),
        raw: None,
    })
}

/// Copies the sensor samples of a ProRes RAW frame into a picture. gpui
/// develops them with the values in `raw`.
///
/// # Errors
///
/// Returns an error if the samples of the frame are not complete, or if there
/// is not enough memory.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn mosaic(frame: &frame::Video, raw: &ForGpu) -> Result<YuvPicture> {
    let (width, height) = (frame.width(), frame.height());
    let row = 2 * width as usize;
    let (data, stride) = ffmpeg_safe::plane(frame, 0).context("ProRes RAW has no pictures")?;
    ensure!(
        stride >= row && data.len() >= stride * (height as usize).saturating_sub(1) + row,
        "ProRes RAW's mosaic is short"
    );
    let mut samples = Vec::with_capacity(row * height as usize);
    for y in 0..height as usize {
        samples.extend_from_slice(&data[y * stride..][..row]);
    }
    let color = YuvColor {
        // It has no Y'CbCr: it develops into BT.2020's light.
        ycbcr_to_rgb: [[0.; 4]; 4],
        to_srgb_primaries: to_srgb_primaries(hdr::Primaries::Bt2020),
        transfer: YuvTransfer::Pq,
        peak_nits: Some(raw.peak_nits),
        chroma_siting: [0.5, 1.],
    };
    Ok(YuvPicture {
        frame: YuvFrame::mosaic(width, height, samples, raw.params, color)?,
        hdr: true,
        // As the picture it develops into is coded.
        colors: Colors {
            range: color::Range::MPEG,
            space: color::Space::BT2020NCL,
            primaries: color::Primaries::BT2020,
            transfer: color::TransferCharacteristic::SMPTE2084,
        },
        scene_curve: None,
        shot_curve: None,
        raw: Some(Arc::new(Kept::of(frame, raw)?)),
    })
}

/// Where `frame`'s first chroma samples sit, in luma samples from its
/// top-left corner (`gpui::YuvColor::chroma_siting`). Video that doesn't say
/// is taken to have them in line with the first column, as MPEG-2 and the
/// codecs since do; JPEG has them between the first two.
fn chroma_siting(frame: &frame::Video) -> [f32; 2] {
    match frame.chroma_location() {
        chroma::Location::Left => [0.5, 1.],
        chroma::Location::Center => [1., 1.],
        chroma::Location::TopLeft => [0.5, 0.5],
        chroma::Location::Top => [1., 0.5],
        chroma::Location::BottomLeft => [0.5, 1.5],
        chroma::Location::Bottom => [1., 1.5],
        chroma::Location::Unspecified if frame.format() == Pixel::YUVJ420P => [1., 1.],
        chroma::Location::Unspecified => [0.5, 1.],
    }
}

/// Columns of the matrix from samples (y, cb, cr, 1), each read as
/// `code / to_code` of a `depth`-bit code, to nonlinear R'G'B' in 0..1.
fn ycbcr_to_rgb((kr, kb): (f32, f32), full_range: bool, depth: u32, to_code: f32) -> [[f32; 4]; 4] {
    let kg = 1. - kr - kb;
    let step = (1u32 << (depth - 8)) as f32;
    let (black, luma_range, center, chroma_range) = if full_range {
        let max = ((1u32 << depth) - 1) as f32;
        (0., max, 128. * step, max)
    } else {
        (16. * step, 219. * step, 128. * step, 224. * step)
    };
    let (y_scale, y_offset) = (to_code / luma_range, -black / luma_range);
    let (c_scale, c_offset) = (to_code / chroma_range, -center / chroma_range);
    let cb = [0., -2. * kb * (1. - kb) / kg, 2. * (1. - kb)];
    let cr = [2. * (1. - kr), -2. * kr * (1. - kr) / kg, 0.];
    let offset = |i: usize| y_offset + c_offset * (cb[i] + cr[i]);
    [
        [y_scale, y_scale, y_scale, 0.],
        [cb[0] * c_scale, cb[1] * c_scale, cb[2] * c_scale, 0.],
        [cr[0] * c_scale, cr[1] * c_scale, cr[2] * c_scale, 0.],
        [offset(0), offset(1), offset(2), 1.],
    ]
}

/// Linear RGB in `primaries` to linear sRGB (BT.709) RGB, as matrix columns.
fn to_srgb_primaries(primaries: hdr::Primaries) -> [[f32; 4]; 4] {
    let [r, g, b] = primaries.to_bt709();
    [
        [r[0], g[0], b[0], 0.],
        [r[1], g[1], b[1], 0.],
        [r[2], g[2], b[2], 0.],
        [0., 0., 0., 1.],
    ]
}

#[cfg(test)]
#[path = "tests/yuv.rs"]
pub mod tests;
