//! The conversion of a frame for the encoder, in one pass on the GPU.
//!
//! The pass does the same work as the CPU does in `VideoEncoder::on_cpu`:
//!
//! - It crops, scales, mirrors and turns the picture, and adds black borders.
//! - It converts HDR to SDR, or applies the reshaping of Dolby Vision.
//! - It applies the gamma to the luma.
//! - It blends the subtitle layer.
//!
//! This module calculates the parameters of the pass, `Convert` and `Tone`.

use std::sync::Arc;

use ::hdr::{
    GRADED_WHITE_NITS, GamutSqueeze, Primaries, REFERENCE_WHITE_NITS, Reshaping, SCENE_PARAMS,
    SHOT_DETAIL_PARAM, SHOT_PARAMS, SceneCurve, ShaderParams, ShotCurve, Squeezes, TONE_PARAMS,
    TV_GAMMA, ToneMapping, Transfer, WHOLE_PICTURE, peak_nits,
};
use ffmpeg::util::{chroma, color};
use ffmpeg::{ffi, frame};
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::Tags;
use filters::Layout;

use crate::Adjustments;
use crate::hdr;

#[path = "convert+macos.rs"]
mod os;

pub(crate) use os::{Gpu, Planes, Running};

/// How a frame's samples lie, as the pass reads them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Source {
    /// Its picture's size, from its luma plane's top left.
    pub size: (u32, u32),
    /// Its luma plane's size, the picture in it, and its chroma planes'.
    pub plane: (u32, u32),
    pub chroma_plane: (u32, u32),
    /// Its chroma's planes: none, both in one, or one each.
    pub chroma: Chroma,
    /// Bits a sample's value has, bytes it takes, and how far up them it
    /// sits.
    pub bits: u32,
    pub bytes: u32,
    pub shift: u32,
    /// Whether its codes are full range, not video range.
    pub full_range: bool,
    /// Where its chroma samples sit, from the middle of the luma pixels
    /// each covers, in luma's pixels across and down: half a pixel left
    /// for H.264's and HEVC's usual siting.
    pub siting: (f32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Chroma {
    None = 0,
    Both = 1,
    Each = 2,
}

impl Source {
    /// Describes the samples of a frame for the pass.
    ///
    /// Returns `None` if the pass cannot read the frame. It needs a luma plane
    /// with at least 8 bits, and then no chroma, or chroma in one or two
    /// planes. All planes must have the same kind of samples.
    pub fn of(frame: &frame::Video, layout: &Layout) -> Option<Self> {
        let luma = layout.planes.first()?;
        let chroma_plane = layout.planes.get(1).unwrap_or(luma);
        let chroma = match layout.planes[1..] {
            [] => Chroma::None,
            [both] if both.channels == 2 => Chroma::Both,
            [cb, cr] if cb.channels == 1 && cr.channels == 1 => Chroma::Each,
            _ => return None,
        };
        let alike = layout.planes.iter().all(|plane| {
            (plane.bits, plane.bytes, plane.shift) == (luma.bits, luma.bytes, luma.shift)
        });
        if !alike || luma.channels != 1 || luma.bits < 8 {
            return None;
        }
        let range = Tags::of_frame(frame).range;
        let (across, down) = match frame.chroma_location() {
            chroma::Location::Left => (-0.5, 0.0),
            chroma::Location::TopLeft => (-0.5, -0.5),
            chroma::Location::Top => (0.0, -0.5),
            chroma::Location::BottomLeft => (-0.5, 0.5),
            chroma::Location::Bottom => (0.0, 0.5),
            chroma::Location::Center | chroma::Location::Unspecified => (0.0, 0.0),
        };
        // Only where chroma has fewer samples than luma.
        let siting = (
            if chroma_plane.width < luma.width {
                across
            } else {
                0.0
            },
            if chroma_plane.height < luma.height {
                down
            } else {
                0.0
            },
        );
        Some(Self {
            size: (
                frame.width().min(luma.width),
                frame.height().min(luma.height),
            ),
            plane: (luma.width, luma.height),
            chroma_plane: (chroma_plane.width, chroma_plane.height),
            chroma,
            bits: luma.bits,
            bytes: luma.bytes,
            shift: luma.shift,
            full_range: range == ffi::AVColorRange::AVCOL_RANGE_JPEG as u32,
            siting,
        })
    }

    /// A code per texel read from its planes, which the pass reads as
    /// parts of their containers' most.
    fn per_texel(&self) -> f32 {
        let most = (1u64 << (8 * self.bytes)) - 1;
        most as f32 / (1u32 << self.shift) as f32
    }
}

/// What the pass makes of a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Mode {
    /// Its YCbCr only scaled, into the encoder's levels.
    Scaled,
    /// HDR10's or HLG's YCbCr, coded by the matrix with luma's weights of
    /// red and blue, in its primaries, fitted to SDR's BT.709.
    ToSdr {
        transfer: Transfer,
        matrix: (f32, f32),
        primaries: Primaries,
    },
    /// Dolby Vision's IPT reshaped by its RPU and fitted to SDR's BT.709.
    ReshapedToSdr,
    /// Dolby Vision's IPT reshaped by its RPU into HDR10.
    ReshapedToHdr10,
}

impl Mode {
    /// Returns the conversion that a frame needs, with its reshaping and the
    /// peak brightness of the video.
    ///
    /// `keeps_colors` tells if the encoder keeps the color tags of the source,
    /// and does not use BT.709. `reshapes` tells if the source is Dolby Vision
    /// in the IPT color space. The peak is in nits, or `None` if it is not
    /// known.
    pub fn of(
        decoded: &frame::Video,
        keeps_colors: bool,
        reshapes: bool,
    ) -> (Self, Option<Reshaping>, Option<f32>) {
        if reshapes && let Some(reshaping) = Reshaping::of(decoded) {
            let mode = if keeps_colors {
                Self::ReshapedToHdr10
            } else {
                Self::ReshapedToSdr
            };
            let peak = reshaping.peak_nits();
            return (mode, Some(reshaping), peak);
        }
        match hdr::transfer(decoded) {
            Some(transfer) if !keeps_colors => {
                let mode = Self::ToSdr {
                    transfer,
                    matrix: weights(hdr::matrix(decoded)),
                    primaries: Primaries::of(decoded),
                };
                (mode, None, peak_nits(decoded))
            }
            _ => (Self::Scaled, None, None),
        }
    }

    /// Whether it fits HDR to SDR.
    fn fits(self) -> bool {
        matches!(self, Self::ToSdr { .. } | Self::ReshapedToSdr)
    }

    fn number(self) -> u32 {
        match self {
            Self::Scaled => 0,
            Self::ToSdr { .. } => 1,
            Self::ReshapedToSdr => 2,
            Self::ReshapedToHdr10 => 3,
        }
    }
}

/// Luma's weights of red and blue in `space`'s matrix: one `hdr::matrix`
/// gives.
fn weights(space: color::Space) -> (f32, f32) {
    match space {
        color::Space::BT709 => (0.2126, 0.0722),
        color::Space::FCC => (0.30, 0.11),
        color::Space::BT470BG | color::Space::SMPTE170M => (0.299, 0.114),
        color::Space::SMPTE240M => (0.212, 0.087),
        _ => (0.2627, 0.0593),
    }
}

/// The frame the pass makes, for the encoder.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Target {
    pub size: (u32, u32),
    /// P010, not NV12.
    pub ten_bit: bool,
    /// Where the picture goes in it, black around it: its left and top,
    /// width and height.
    pub picture: [u32; 4],
}

/// How the pass converts a frame: `convert.metal`'s `Convert`.
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(crate) struct Convert {
    picture: [u32; 4],
    frame: [u32; 4],
    drawn: [u32; 4],
    kind: [u32; 4],
    to_source_x: [f32; 4],
    to_source_y: [f32; 4],
    luma_bounds: [f32; 4],
    chroma_bounds: [f32; 4],
    siting: [f32; 4],
    levels: [f32; 4],
    codes: [f32; 4],
    matrix: [[f32; 4]; 3],
    primaries: [[f32; 4]; 3],
    out_matrix: [[f32; 4]; 3],
    out_levels: [f32; 4],
    out_most: [f32; 4],
    source: [f32; 4],
}

impl Convert {
    /// Calculates the parameters to convert a frame, without a subtitle layer.
    ///
    /// `peak` is the peak brightness of the video in nits, or `None` if it is
    /// not known.
    pub fn new(
        source: &Source,
        mode: Mode,
        target: &Target,
        adjustments: Option<&Adjustments>,
        peak: Option<f32>,
    ) -> Self {
        let [left, top, width, height] = target.picture;
        let out_bits = if target.ten_bit { 10 } else { 8 };
        let identity = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        let (transfer, matrix, primaries) = match mode {
            Mode::ToSdr {
                transfer,
                matrix,
                primaries,
            } => {
                let number = match transfer {
                    Transfer::Pq => 1,
                    Transfer::Hlg => 2,
                };
                (number, ycbcr_to_rgb(matrix), primaries)
            }
            // Dolby Vision is reshaped into BT.2020.
            _ => (0, identity, Primaries::Bt2020),
        };
        let out_matrix = match mode {
            Mode::Scaled => identity,
            Mode::ReshapedToHdr10 => rgb_to_ycbcr(weights(color::Space::BT2020NCL)),
            _ => rgb_to_ycbcr(weights(color::Space::BT709)),
        };
        let [x, y] = to_source(source, adjustments);
        let kept = kept(source, adjustments);
        Self {
            picture: [left, top, left + width, top + height],
            frame: [target.size.0, target.size.1, 0, 0],
            drawn: [0; 4],
            kind: [
                mode.number(),
                transfer,
                source.chroma as u32,
                if target.ten_bit { 6 } else { 0 },
            ],
            to_source_x: x,
            to_source_y: y,
            luma_bounds: bounds(kept, source.plane, source.plane),
            chroma_bounds: bounds(kept, source.plane, source.chroma_plane),
            // Only scaled, chroma's taken as swscale scales it, sited
            // alike either side; converted, from where the frame says it
            // sits, as swscale reads it to convert it.
            siting: match mode {
                Mode::Scaled => [0.0; 4],
                _ => [
                    -source.siting.0 / source.plane.0 as f32,
                    -source.siting.1 / source.plane.1 as f32,
                    0.0,
                    0.0,
                ],
            },
            levels: levels(source.bits, source.full_range),
            codes: [
                source.per_texel(),
                source.per_texel(),
                (1u32 << source.bits) as f32,
                adjustments.map_or(1.0, |adjustments| adjustments.gamma as f32),
            ],
            matrix,
            primaries: primaries
                .to_bt709()
                .map(|[red, green, blue]| [red, green, blue, 0.0]),
            out_matrix,
            out_levels: levels(out_bits, false),
            out_most: [
                ((1u32 << out_bits) - 1) as f32,
                peak.map_or(0.0, |nits| nits / REFERENCE_WHITE_NITS),
                1.0 / TV_GAMMA,
                0.0,
            ],
            source: [
                source.size.0 as f32 / source.plane.0 as f32,
                source.size.1 as f32 / source.plane.1 as f32,
                0.0,
                0.0,
            ],
        }
    }

    /// Returns `true` if the pass converts HDR to SDR.
    pub fn fits(&self) -> bool {
        matches!(self.kind[0], 1 | 2)
    }

    /// Returns the width and height of the picture in the frame, in pixels.
    pub fn picture_size(&self) -> (u64, u64) {
        let [left, top, right, bottom] = self.picture;
        (
            u64::from(right.saturating_sub(left)),
            u64::from(bottom.saturating_sub(top)),
        )
    }

    /// Adds a subtitle layer to the pass.
    ///
    /// `at` is the position of the layer in the frame. `drawn` gives the left,
    /// top, right and bottom of the part that has content, in pixels of the
    /// frame.
    pub fn blending(&mut self, at: (u32, u32), drawn: [u32; 4]) {
        self.frame[2..].copy_from_slice(&[at.0, at.1]);
        self.drawn = drawn;
    }

    /// Returns the point of the source that the pass samples for a point of
    /// the picture.
    ///
    /// All values are fractions of the width or the height.
    #[cfg(test)]
    pub fn sampled_at(&self, across: f32, down: f32) -> (f32, f32) {
        let at = |row: [f32; 4]| row[0] * across + row[1] * down + row[2];
        (at(self.to_source_x), at(self.to_source_y))
    }
}

/// What's kept of the source's picture, as `adjust::crop` crops it: its
/// left, top, right and bottom, in luma's pixels.
fn kept(source: &Source, adjustments: Option<&Adjustments>) -> [u32; 4] {
    let (width, height) = source.size;
    let [left, top, right, bottom] =
        adjustments.map_or([0; 4], |adjustments| adjustments.cropped(width, height));
    [
        left,
        top,
        width.saturating_sub(right).max(left + 1),
        height.saturating_sub(bottom).max(top + 1),
    ]
}

/// The least and most a plane of `plane`'s size is sampled at, as parts
/// of luma's, `luma`'s size: at the middles of its first and last texels
/// in `kept`, so none past it bleeds in, as swscale takes the pixels at a
/// picture's edges for those past it.
fn bounds([left, top, right, bottom]: [u32; 4], luma: (u32, u32), plane: (u32, u32)) -> [f32; 4] {
    let (width, height) = (luma.0 as f32, luma.1 as f32);
    let (half_x, half_y) = (0.5 / plane.0 as f32, 0.5 / plane.1 as f32);
    let least = [left as f32 / width + half_x, top as f32 / height + half_y];
    let most = [
        right as f32 / width - half_x,
        bottom as f32 / height - half_y,
    ];
    [
        least[0],
        least[1],
        most[0].max(least[0]),
        most[1].max(least[1]),
    ]
}

/// From a point of the picture, as parts of its width and height, to
/// where it's sampled in the source's planes, as parts of theirs: turned
/// back and mirrored back, as `adjust::turn_plane` turns, into the part
/// `adjust::crop` keeps.
fn to_source(source: &Source, adjustments: Option<&Adjustments>) -> [[f32; 4]; 2] {
    let (turns, mirrored) = adjustments.map_or((0, false), |adjustments| {
        (adjustments.turns % 4, adjustments.mirrored)
    });
    let [left, top, right, bottom] = kept(source, adjustments);
    // Into the picture before it was turned: rows of across, down and 1.
    let [mut across, down]: [[f32; 3]; 2] = match turns {
        0 => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        1 => [[0.0, 1.0, 0.0], [-1.0, 0.0, 1.0]],
        2 => [[-1.0, 0.0, 1.0], [0.0, -1.0, 1.0]],
        _ => [[0.0, -1.0, 1.0], [1.0, 0.0, 0.0]],
    };
    if mirrored {
        across = [-across[0], -across[1], 1.0 - across[2]];
    }
    // Then into what's kept of the source, in its planes.
    let kept = ((right - left) as f32, (bottom - top) as f32);
    let plane = (source.plane.0 as f32, source.plane.1 as f32);
    let into = |row: [f32; 3], kept: f32, from: u32, plane: f32| {
        [
            row[0] * kept / plane,
            row[1] * kept / plane,
            (row[2] * kept + from as f32) / plane,
            0.0,
        ]
    };
    [
        into(across, kept.0, left, plane.0),
        into(down, kept.1, top, plane.1),
    ]
}

/// Levels of `bits` codes: luma's black and span, chroma's middle and
/// span, in video range or full.
fn levels(bits: u32, full_range: bool) -> [f32; 4] {
    if full_range {
        let most = ((1u32 << bits) - 1) as f32;
        [0.0, most, (1u32 << (bits - 1)) as f32, most]
    } else {
        let unit = (1u32 << (bits - 8)) as f32;
        [16.0 * unit, 219.0 * unit, 128.0 * unit, 224.0 * unit]
    }
}

/// Rows from YCbCr signals (luma from 0, chroma around it) to R'G'B', by
/// a matrix with luma's weights of red and blue.
pub(crate) fn ycbcr_to_rgb((kr, kb): (f32, f32)) -> [[f32; 4]; 3] {
    let kg = 1.0 - kr - kb;
    [
        [1.0, 0.0, 2.0 * (1.0 - kr), 0.0],
        [
            1.0,
            -2.0 * kb * (1.0 - kb) / kg,
            -2.0 * kr * (1.0 - kr) / kg,
            0.0,
        ],
        [1.0, 2.0 * (1.0 - kb), 0.0, 0.0],
    ]
}

/// Rows from R'G'B' to YCbCr signals, by a matrix with luma's weights of
/// red and blue.
pub(crate) fn rgb_to_ycbcr((kr, kb): (f32, f32)) -> [[f32; 4]; 3] {
    let kg = 1.0 - kr - kb;
    let (blue, red) = (2.0 * (1.0 - kb), 2.0 * (1.0 - kr));
    [
        [kr, kg, kb, 0.0],
        [-kr / blue, -kg / blue, 0.5, 0.0],
        [0.5, -kg / red, -kb / red, 0.0],
    ]
}

/// How the pass fits HDR to SDR: `convert.metal`'s `Tone`, as
/// `hdr::TvMapper` fits it on the CPU.
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub(crate) struct Tone {
    scene: [f32; SCENE_PARAMS],
    shot: [f32; SHOT_PARAMS],
    curve: [f32; TONE_PARAMS],
    /// SDR white in nits where the shot's colors are squeezed into BT.709's
    /// gamut, by the table of `Tone::squeeze`; 0 where they aren't.
    gamut_white: f32,
    /// The part of its frames the shot's picture fills, which tone detail
    /// is held within (`ShotFit::picture`).
    picture: [f32; 4],
}

const _: () = assert!(SCENE_PARAMS == 20 && SHOT_PARAMS == 32 && TONE_PARAMS == 32);

impl Tone {
    /// Calculates the tone mapping parameters for a frame.
    ///
    /// If `tone.own` is `true`, the frame uses its own curves: first those of
    /// Dolby Vision, then those of HDR10+. Without them, it uses `tone.curve`.
    /// `peak` is the peak brightness of the video in nits, or `None` if it is
    /// not known. `squeezed` says whether [`squeeze`](Self::squeeze) returned a
    /// table for the frame.
    pub fn of(
        decoded: &frame::Video,
        mode: Mode,
        tone: ToneMapping,
        peak: Option<f32>,
        squeezed: bool,
    ) -> Self {
        let own = mode.fits() && tone.own;
        let scene = own
            .then(|| SceneCurve::of(decoded))
            .flatten()
            .map_or([0.0; SCENE_PARAMS], |curve| {
                curve.params(REFERENCE_WHITE_NITS)
            });
        let shot = own_shot(decoded, mode, tone);
        let fit = shot.map(|curve| curve.fitted(GRADED_WHITE_NITS, Primaries::Bt709));
        let gamut_white = fit.filter(|_| squeezed).map_or(0.0, |fit| fit.white);
        Self {
            scene,
            shot: fit.map_or([0.0; SHOT_PARAMS], |fit| fit.params()),
            curve: tone.curve.params(1.0, peak),
            gamut_white,
            picture: fit.map_or(WHOLE_PICTURE, |fit| fit.picture),
        }
    }

    /// Returns the table that reduces the colors of a Dolby Vision shot to the
    /// BT.709 gamut.
    ///
    /// A gamut is the range of colors that a display can show. The table comes
    /// from `squeezes`, which keeps it for the next frames. Returns `None` if
    /// the shot does not use its own curve, or if the gamut of its
    /// mastering display is not wider than BT.709.
    pub fn squeeze(
        decoded: &frame::Video,
        mode: Mode,
        tone: ToneMapping,
        squeezes: &mut Squeezes,
    ) -> Option<Arc<GamutSqueeze>> {
        own_shot(decoded, mode, tone)?.squeeze(Primaries::Bt709, squeezes)
    }

    /// Returns `true` if the pass reduces the colors of the shot to the BT.709
    /// gamut.
    pub fn squeezes(&self) -> bool {
        self.gamut_white > 0.0
    }

    /// Turns off the reduction to the BT.709 gamut, for a pass without its
    /// table.
    pub fn without_gamut_squeeze(&mut self) {
        self.gamut_white = 0.0;
    }

    /// Returns `true` if the shot keeps tone detail.
    ///
    /// Tone detail is the small differences in brightness that the tone
    /// mapping removes without this step.
    pub fn keeps_tone_detail(&self) -> bool {
        self.shot[SHOT_DETAIL_PARAM] > 0.0
    }

    /// Turns off the tone detail, for a pass that does not calculate it.
    pub fn without_tone_detail(&mut self) {
        self.shot[SHOT_DETAIL_PARAM] = 0.0;
    }
}

/// The curve of `decoded`'s Dolby Vision shot, where `mode` fits it and
/// `tone` says to by its own curves.
fn own_shot(decoded: &frame::Video, mode: Mode, tone: ToneMapping) -> Option<ShotCurve> {
    (mode.fits() && tone.own).then(|| ShotCurve::of(decoded))?
}

/// Dolby Vision's reshaping as the pass takes it, else as many zeros.
pub(crate) fn dovi_bytes(reshaping: Option<&Reshaping>) -> Vec<u8> {
    match reshaping {
        Some(reshaping) => reshaping.shader_params().as_bytes().to_vec(),
        None => vec![0; size_of::<ShaderParams>()],
    }
}

#[cfg(test)]
#[path = "tests/convert.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/convert_hardware.rs"]
mod hardware;
