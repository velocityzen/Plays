//! Reshaping of Dolby Vision pictures in the IPT color space.
//!
//! The pictures of profiles 5, 10.0 and 20 are IPT, not YCbCr. They look green
//! and purple if a player shows them as YCbCr. The RPU (reference processing
//! unit) of each frame has the curves and matrices that convert them to normal
//! HDR light. FFmpeg reads it into `AV_FRAME_DATA_DOVI_METADATA`.
//!
//! The conversion has these steps:
//!
//! 1. Each component goes through its own curve, which has several pieces. A
//!    piece is a polynomial, or MMR (multivariate multiple regression), which
//!    mixes all three components.
//! 2. A matrix converts IPT to PQ-coded LMS.
//! 3. The PQ curve and a second matrix convert LMS to linear BT.2020 light.
//!
//! The function `dovi_light` of the Metal prelude does the same on the GPU,
//! with the values of [`ShaderParams`].

use ffmpeg_next::{ffi, frame};
use ffmpeg_safe::Rpu;
use ffmpeg_safe::sys::{self, MAX_PIECES};

use crate::tables::unit;
use crate::tone::lower;
use crate::{Gamut, Primaries, plausible_peak, pq_to_nits, scene_peak};

/// What HDR10's chromaticities are in parts of, as its SEI has them.
const CHROMATICITY_DENOMINATOR: f64 = 50000.0;

/// What HDR10's mastering luminances are in parts of, as level 6's black
/// and HDR10's SEI have them.
const LUMINANCE_DENOMINATOR: i32 = 10000;

/// From BT.2020's Hunt-Pointer-Estevez LMS, without crosstalk, to BT.2020
/// RGB. The RPU's own linear matrix comes first (libplacebo's values).
const LMS_TO_BT2020: [[f32; 3]; 3] = [
    [3.064_396_8, -2.165_961_3, 0.101_557_41],
    [-0.656_131_3, 1.785_569_4, -0.129_439_5],
    [0.017_360_633, -0.047_244_53, 1.029_889_5],
];

#[derive(Clone, Copy, Debug)]
enum Piece {
    /// Coefficients of x⁰, x¹ and x².
    Polynomial([f32; 3]),
    /// Multivariate multiple regression over all three components, up to
    /// the third power.
    Mmr {
        order: usize,
        constant: f32,
        /// Per power: the weights of s₀, s₁, s₂, s₀s₁, s₀s₂, s₁s₂, s₀s₁s₂.
        /// None past its order.
        coefficients: [[f32; 7]; 3],
    },
}

impl Piece {
    /// `s` reshaped by this piece, of a pixel whose samples are `all`.
    #[inline(always)]
    fn at(&self, s: f32, [a, b, c]: [f32; 3]) -> f32 {
        match *self {
            Self::Polynomial(coefficients) => polynomial(coefficients, s),
            Self::Mmr {
                constant,
                coefficients: ref weights,
                ..
            } => mmr(constant, weights, a, b, c),
        }
    }

    /// MMR to the power `order` (1 to 3, none said being the first), its
    /// weights past it none.
    fn mmr(order: usize, constant: f32, coefficients: [[f32; 7]; 3]) -> Self {
        let order = order.clamp(1, 3);
        let mut weights = [[0.0; 7]; 3];
        weights[..order].copy_from_slice(&coefficients[..order]);
        Self::Mmr {
            order,
            constant,
            coefficients: weights,
        }
    }
}

#[inline(always)]
fn polynomial([c0, c1, c2]: [f32; 3], s: f32) -> f32 {
    (c2 * s + c1) * s + c0
}

/// MMR of a pixel's samples `a`, `b` and `c`: each term's powers weighed
/// apart (by Horner's rule), then the terms summed in pairs, so there's no
/// one long chain of adds.
#[inline(always)]
fn mmr(constant: f32, weights: &[[f32; 7]; 3], a: f32, b: f32, c: f32) -> f32 {
    let ab = a * b;
    let terms = [a, b, c, ab, a * c, b * c, ab * c];
    let weighed: [f32; 7] = std::array::from_fn(|t| {
        let term = terms[t];
        term * (weights[0][t] + term * (weights[1][t] + term * weights[2][t]))
    });
    let [t0, t1, t2, t3, t4, t5, t6] = weighed;
    constant + (((t0 + t1) + (t2 + t3)) + ((t4 + t5) + t6))
}

/// One component's reshaping: pieces between pivots, in signals over
/// 2^bit depth, as many as its RPU has, up to `MAX_PIECES`.
#[derive(Clone, Copy, Debug)]
struct Curve {
    first: f32,
    last: f32,
    /// The pivots between pieces, then 2 (above any signal) for each piece
    /// it hasn't.
    inner: [f32; MAX_PIECES - 1],
    /// Its pieces, the first `count` of these.
    pieces: [Piece; MAX_PIECES],
    count: usize,
}

impl Curve {
    /// A curve without pieces, whose pivots are above any signal.
    const NONE: Self = Self {
        first: 0.0,
        last: 0.0,
        inner: [2.0; MAX_PIECES - 1],
        pieces: [Piece::Polynomial([0.0; 3]); MAX_PIECES],
        count: 0,
    };

    /// `pieces` between `pivots`, one more of them than of pieces.
    #[cfg(test)]
    fn new(pivots: &[f32], pieces: &[Piece]) -> Self {
        debug_assert!(pivots.len() == pieces.len() + 1 && pieces.len() <= MAX_PIECES);
        let mut inner = [2.0; MAX_PIECES - 1];
        let between = &pivots[1..pivots.len() - 1];
        inner[..between.len()].copy_from_slice(between);
        let mut all = [Piece::Polynomial([0.0; 3]); MAX_PIECES];
        for (all, &piece) in all.iter_mut().zip(pieces) {
            *all = match piece {
                Piece::Mmr {
                    order,
                    constant,
                    coefficients,
                } => Piece::mmr(order, constant, coefficients),
                polynomial => polynomial,
            };
        }
        Self {
            first: pivots[0],
            last: pivots[pivots.len() - 1],
            inner,
            pieces: all,
            count: pieces.len(),
        }
    }

    fn first(&self) -> f32 {
        self.first
    }

    fn last(&self) -> f32 {
        self.last
    }

    /// The pivots between its pieces.
    fn between(&self) -> &[f32] {
        &self.inner[..self.count - 1]
    }

    /// The index of the piece for `s`, which is within the pivots: as many
    /// on as the pivots between pieces it's at or past.
    #[inline]
    fn piece(&self, s: f32) -> usize {
        let past = self.between().iter().filter(|&&pivot| s >= pivot).count();
        past.min(MAX_PIECES - 1)
    }

    /// `piece`, comparing all seven pivots, the rest above any signal: no
    /// branch, for a pixel among others the compiler works out at once.
    #[inline(always)]
    fn piece_among(&self, s: f32) -> usize {
        let past: u32 = self.inner.iter().map(|&pivot| u32::from(s >= pivot)).sum();
        (past as usize).min(MAX_PIECES - 1)
    }

    /// The reshaped component, from all three (clamped to their curves).
    #[inline]
    fn apply(&self, own: f32, all: [f32; 3]) -> f32 {
        unit(self.pieces[self.piece(own)].at(own, all))
    }

    /// Its component of `N` pixels reshaped, from their own `samples` and
    /// all three components' (clamped to their curves). Each piece the
    /// pixels fall in is worked out for all of them at once, each pixel
    /// keeping its own: neighbors mostly fall in one.
    #[inline(always)]
    fn reshape<const N: usize>(&self, samples: &[f32; N], all: &[[f32; N]; 3]) -> [f32; N] {
        let (low, high) = samples
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(low, high), &s| {
                (low.min(s), high.max(s))
            });
        let (first, last) = (self.piece(low), self.piece(high));
        let mut out = self.reshape_by(first, samples, all);
        for piece in first + 1..=last {
            let by = self.reshape_by(piece, samples, all);
            for ((out, by), &s) in out.iter_mut().zip(by).zip(samples) {
                if self.piece_among(s) == piece {
                    *out = by;
                }
            }
        }
        for out in &mut out {
            *out = unit(*out);
        }
        out
    }

    /// `samples` reshaped by piece `piece`, all `N` pixels at once.
    #[inline(always)]
    fn reshape_by<const N: usize>(
        &self,
        piece: usize,
        samples: &[f32; N],
        [a, b, c]: &[[f32; N]; 3],
    ) -> [f32; N] {
        let mut out = [0.0; N];
        // Which math, once for all of them.
        match self.pieces[piece] {
            Piece::Polynomial(coefficients) => {
                for (out, &s) in out.iter_mut().zip(samples) {
                    *out = polynomial(coefficients, s);
                }
            }
            Piece::Mmr {
                constant,
                coefficients: ref weights,
                ..
            } => {
                for (i, out) in out.iter_mut().enumerate() {
                    *out = mmr(constant, weights, a[i], b[i], c[i]);
                }
            }
        }
        out
    }
}

/// The reshaping curves and matrices of a Dolby Vision frame, from its RPU.
///
/// The RPU (reference processing unit) is the metadata that Dolby Vision adds
/// to each frame.
#[derive(Clone, Debug)]
pub struct Reshaping {
    curves: [Curve; 3],
    /// Rows from reshaped IPT to PQ-encoded LMS, with the RPU's offset
    /// folded into the last column.
    ipt_to_lms: [[f32; 4]; 3],
    /// Rows from linear LMS to linear BT.2020 RGB.
    lms_to_rgb: [[f32; 3]; 3],
    /// The peak of the display it was mastered on, in nits, or its shot's,
    /// whichever is lower, if it says.
    peak_nits: Option<f32>,
}

impl Reshaping {
    /// Reads the reshaping from the RPU of `frame`.
    ///
    /// The color tags of the frame have no effect. Returns `None` if the frame
    /// has no RPU, or if the RPU is not valid.
    pub fn of(frame: &frame::Video) -> Option<Self> {
        let rpu = ffmpeg_safe::rpu(frame)?;
        Self::peaking(rpu.header, rpu.mapping, rpu.color, rpu_peak(&rpu))
    }

    /// The reshaping of these parts of an RPU, peaking where its mastering
    /// display does.
    #[cfg(any(test, feature = "testing"))]
    pub(crate) fn new(
        header: &sys::RpuDataHeader,
        mapping: &sys::DataMapping,
        color: &sys::ColorMetadata,
    ) -> Option<Self> {
        Self::peaking(header, mapping, color, mastered_peak(color))
    }

    /// The reshaping of these parts of an RPU, whose video peaks at
    /// `peak_nits`. Made in place: it's a few kilobytes.
    #[inline]
    fn peaking(
        header: &sys::RpuDataHeader,
        mapping: &sys::DataMapping,
        color: &sys::ColorMetadata,
        peak_nits: Option<f32>,
    ) -> Option<Self> {
        if !(8..=16).contains(&header.bl_bit_depth) || header.coef_log2_denom > 32 {
            return None;
        }
        let pivot_scale = 1.0 / f64::from(1u32 << header.bl_bit_depth);
        let coef_scale = 1.0 / (1u64 << header.coef_log2_denom) as f64;
        let coef = |c: i64| (c as f64 * coef_scale) as f32;
        let mut curves = [Curve::NONE; 3];
        for (out, curve) in curves.iter_mut().zip(&mapping.curves) {
            let pivots = usize::from(curve.num_pivots);
            if !(2..=MAX_PIECES + 1).contains(&pivots) {
                return None;
            }
            let at = |i: usize| (f64::from(curve.pivots[i]) * pivot_scale) as f32;
            out.first = at(0);
            out.last = at(pivots - 1);
            out.count = pivots - 1;
            for (i, pivot) in out.inner[..pivots - 2].iter_mut().enumerate() {
                *pivot = at(i + 1);
            }
            for (i, piece) in out.pieces[..pivots - 1].iter_mut().enumerate() {
                *piece = if curve.mapping_idc[i] == sys::MAPPING_MMR {
                    Piece::mmr(
                        usize::from(curve.mmr_order[i]),
                        coef(curve.mmr_constant[i]),
                        curve.mmr_coef[i].map(|power| power.map(coef)),
                    )
                } else {
                    let order = usize::from(curve.poly_order[i]);
                    Piece::Polynomial(std::array::from_fn(|k| {
                        if k <= order {
                            coef(curve.poly_coef[i][k])
                        } else {
                            0.0
                        }
                    }))
                };
            }
        }

        let q = |r: ffi::AVRational| {
            if r.den == 0 {
                0.0
            } else {
                (f64::from(r.num) / f64::from(r.den)) as f32
            }
        };
        let matrix = |m: &[ffi::AVRational; 9]| -> [[f32; 3]; 3] {
            std::array::from_fn(|row| std::array::from_fn(|col| q(m[row * 3 + col])))
        };
        let nonlinear = matrix(&color.ycc_to_rgb_matrix);
        let offset = color.ycc_to_rgb_offset.map(q);
        let ipt_to_lms = nonlinear.map(|row| {
            let shift = row.iter().zip(offset).map(|(m, o)| m * o).sum::<f32>();
            [row[0], row[1], row[2], -shift]
        });
        let linear = matrix(&color.rgb_to_lms_matrix);
        let lms_to_rgb = std::array::from_fn(|row| {
            std::array::from_fn(|col| (0..3).map(|k| LMS_TO_BT2020[row][k] * linear[k][col]).sum())
        });
        Some(Self {
            curves,
            ipt_to_lms,
            lms_to_rgb,
            peak_nits,
        })
    }

    /// Returns the peak brightness of the video in nits, or `None` if the RPU
    /// does not give it.
    ///
    /// A reshaping from [`of`](Self::of) has the peak that [`rpu_peak`]
    /// returns.
    pub fn peak_nits(&self) -> Option<f32> {
        self.peak_nits
    }

    /// Converts the three samples of a pixel to PQ-coded LMS.
    ///
    /// A sample is the code of a component, divided by 2 to the power of the
    /// bit depth.
    #[inline]
    pub fn lms_signal(&self, samples: [f32; 3]) -> [f32; 3] {
        let clamped: [f32; 3] = std::array::from_fn(|c| {
            let curve = &self.curves[c];
            samples[c].max(curve.first()).min(curve.last())
        });
        let ipt = std::array::from_fn(|c| self.curves[c].apply(clamped[c], clamped));
        self.ipt_to_lms(ipt)
    }

    /// Reshaped IPT to PQ-encoded LMS.
    #[inline(always)]
    fn ipt_to_lms(&self, ipt: [f32; 3]) -> [f32; 3] {
        self.ipt_to_lms.map(|row| {
            let signal = row[0] * ipt[0] + row[1] * ipt[1] + row[2] * ipt[2] + row[3];
            unit(signal)
        })
    }

    /// Converts the samples of `N` pixels to PQ-coded LMS.
    ///
    /// This does the same as [`lms_signal`](Self::lms_signal), but the
    /// compiler can use vector instructions. The samples are grouped by
    /// component, and so is the result.
    #[inline(always)]
    pub fn lms_signals<const N: usize>(&self, samples: [[f32; N]; 3]) -> [[f32; N]; 3] {
        let mut clamped = samples;
        for (samples, curve) in clamped.iter_mut().zip(&self.curves) {
            for s in samples {
                *s = s.max(curve.first()).min(curve.last());
            }
        }
        // A loop, not `array::from_fn`, whose closure needn't be inlined.
        let mut ipt = [[0.0; N]; 3];
        for (ipt, (curve, samples)) in ipt.iter_mut().zip(self.curves.iter().zip(&clamped)) {
            *ipt = curve.reshape(samples, &clamped);
        }
        let mut lms = [[0.0; N]; 3];
        for i in 0..N {
            let pixel = self.ipt_to_lms([ipt[0][i], ipt[1][i], ipt[2][i]]);
            for (lms, signal) in lms.iter_mut().zip(pixel) {
                lms[i] = signal;
            }
        }
        lms
    }

    /// Converts linear LMS to linear BT.2020 RGB.
    ///
    /// The unit of the light stays the same. Negative values, which are
    /// outside BT.2020, become 0.
    #[inline]
    pub fn lms_to_rgb(&self, lms: [f32; 3]) -> [f32; 3] {
        self.lms_to_rgb
            .map(|row| (row[0] * lms[0] + row[1] * lms[1] + row[2] * lms[2]).max(0.0))
    }

    /// Converts the linear LMS of `N` pixels to linear BT.2020 RGB.
    ///
    /// This does the same as [`lms_to_rgb`](Self::lms_to_rgb). The values are
    /// grouped by component, and so is the result.
    #[inline(always)]
    pub fn lms_to_rgbs<const N: usize>(&self, lms: [[f32; N]; 3]) -> [[f32; N]; 3] {
        let mut rgb = [[0.0; N]; 3];
        for i in 0..N {
            let pixel = self.lms_to_rgb([lms[0][i], lms[1][i], lms[2][i]]);
            for (rgb, c) in rgb.iter_mut().zip(pixel) {
                rgb[i] = c;
            }
        }
        rgb
    }

    /// Returns the curves and matrices in the layout of the shaders.
    pub fn shader_params(&self) -> ShaderParams {
        let curves = self.curves.each_ref().map(|curve| {
            let mut pivots = [[2.0; 4]; 2];
            for (i, &pivot) in curve.between().iter().enumerate() {
                pivots[i / 4][i % 4] = pivot;
            }
            let mut pieces = [ShaderPiece::default(); MAX_PIECES];
            for (piece, out) in curve.pieces[..curve.count].iter().zip(&mut pieces) {
                match *piece {
                    Piece::Polynomial([c0, c1, c2]) => out.poly = [c0, c1, c2, 0.0],
                    Piece::Mmr {
                        order,
                        constant,
                        coefficients,
                    } => {
                        out.poly = [constant, 0.0, 0.0, order as f32];
                        for (k, c) in coefficients.iter().enumerate() {
                            out.mmr[2 * k] = [c[0], c[1], c[2], 0.0];
                            out.mmr[2 * k + 1] = [c[3], c[4], c[5], c[6]];
                        }
                    }
                }
            }
            ShaderCurve {
                bounds: [curve.first(), curve.last(), curve.count as f32, 0.0],
                pivots,
                pieces,
            }
        });
        ShaderParams {
            ipt_to_lms: self.ipt_to_lms,
            lms_to_rgb: self.lms_to_rgb.map(|[a, b, c]| [a, b, c, 0.0]),
            curves,
        }
    }
}

/// Returns the peak of the mastering display in nits, from the `color` part of
/// an RPU.
///
/// The mastering display is the display on which the video was graded. Returns
/// `None` if the value is not a [`plausible_peak`].
pub fn mastered_peak(color: &sys::ColorMetadata) -> Option<f32> {
    plausible_peak(pq_to_nits(f32::from(color.source_max_pq) / 4095.0))
}

/// Returns the peak brightness of a Dolby Vision shot in nits, or `None` if
/// the RPU does not give it.
///
/// This is the peak of the mastering display or the brightest signal of the
/// shot (level 1), whichever is lower. Without a valid level 1, the `MaxCLL`
/// value of the whole video (level 6) replaces the value of the shot.
pub fn rpu_peak(rpu: &Rpu) -> Option<f32> {
    let shot = rpu
        .level1
        .and_then(|level1| scene_peak(pq_to_nits(f32::from(level1.max_pq) / 4095.0)))
        .or_else(|| {
            rpu.block::<sys::DmLevel6>()
                .and_then(|level6| plausible_peak(f32::from(level6.max_cll)))
        });
    lower(mastered_peak(rpu.color), shot)
}

/// Returns the static HDR10 metadata for a Dolby Vision frame that is sent as
/// HDR10.
///
/// The first value describes the mastering display. Its primaries come from
/// level 9. Without a valid level 9, they are P3 with a D65 white, as on the
/// mastering displays of Dolby. The peak and the black come from level 6, or
/// from the `color` part of the RPU if level 6 does not give them.
///
/// The second value has `MaxCLL` and `MaxFALL`, the brightness of the
/// brightest pixel and of the brightest frame on average. It is `None` if
/// there is no level 6.
pub fn hdr10_values(rpu: &Rpu) -> (sys::MasteringDisplay, Option<sys::ContentLightLevel>) {
    let level6 = rpu.block::<sys::DmLevel6>();
    let gamut = rpu
        .block::<sys::DmLevel9>()
        .and_then(crate::shot::mastering_gamut)
        .unwrap_or_else(|| Gamut::of_screen(Primaries::DisplayP3));
    let chromaticity = |value: f64| ffi::AVRational {
        num: (value * CHROMATICITY_DENOMINATOR).round() as i32,
        den: CHROMATICITY_DENOMINATOR as i32,
    };
    let nits = |pq: u16| ffi::AVRational {
        num: (pq_to_nits(f32::from(pq) / 4095.0) * LUMINANCE_DENOMINATOR as f32).round() as i32,
        den: LUMINANCE_DENOMINATOR,
    };
    let (max_luminance, min_luminance) = match level6 {
        Some(level6) if level6.max_luminance > 0 => (
            ffi::AVRational {
                num: i32::from(level6.max_luminance),
                den: 1,
            },
            ffi::AVRational {
                num: i32::from(level6.min_luminance),
                den: LUMINANCE_DENOMINATOR,
            },
        ),
        _ => (nits(rpu.color.source_max_pq), nits(rpu.color.source_min_pq)),
    };
    let display = sys::MasteringDisplay {
        display_primaries: gamut.chromaticities().map(|xy| xy.map(chromaticity)),
        white_point: gamut.white().map(chromaticity),
        min_luminance,
        max_luminance,
        has_primaries: 1,
        has_luminance: 1,
    };
    let light = level6.map(|level6| sys::ContentLightLevel {
        max_cll: level6.max_cll.into(),
        max_fall: level6.max_fall.into(),
    });
    (display, light)
}

/// The curves and matrices of a [`Reshaping`], in the layout of the shaders.
///
/// Pass the bytes from [`as_bytes`](Self::as_bytes) to `dovi_light` of the
/// Metal prelude, as its `DoviParams`. The layout has only `float4` values, so
/// it has no padding.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ShaderParams {
    /// Rows from reshaped IPT (and 1) to PQ-encoded LMS.
    ipt_to_lms: [[f32; 4]; 3],
    /// Rows from linear LMS to linear BT.2020 RGB.
    lms_to_rgb: [[f32; 4]; 3],
    curves: [ShaderCurve; 3],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ShaderCurve {
    /// The first and last pivot, and the number of pieces.
    bounds: [f32; 4],
    /// The pivots between pieces, padded with 2 (above any signal).
    pivots: [[f32; 4]; 2],
    pieces: [ShaderPiece; MAX_PIECES],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ShaderPiece {
    /// A polynomial's coefficients of x⁰, x¹ and x², or MMR's constant;
    /// then MMR's order, 0 for a polynomial.
    poly: [f32; 4],
    /// MMR weights for each power: of s₀, s₁, s₂, then of s₀s₁, s₀s₂, s₁s₂,
    /// s₀s₁s₂.
    mmr: [[f32; 4]; 6],
}

impl ShaderParams {
    /// Returns the parameters as bytes, for a GPU buffer.
    pub fn as_bytes(&self) -> &[u8] {
        // SAFETY: the struct is plain f32s with no padding.
        unsafe { std::slice::from_raw_parts((self as *const Self).cast(), size_of::<Self>()) }
    }

    /// Reads parameters from the bytes that [`as_bytes`](Self::as_bytes)
    /// returns.
    ///
    /// Returns `None` if the length is not correct.
    #[cfg(any(test, feature = "testing"))]
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != size_of::<Self>() {
            return None;
        }
        // SAFETY: the length matches, and any f32s are valid.
        Some(unsafe { std::ptr::read_unaligned(bytes.as_ptr().cast()) })
    }

    /// Converts the three samples of a pixel to linear BT.2020 light in nits,
    /// as the shader does.
    ///
    /// Tests use it to check the layout of the parameters.
    #[cfg(any(test, feature = "testing"))]
    pub fn light(&self, samples: [f32; 3]) -> [f32; 3] {
        let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        let sig: [f32; 3] = std::array::from_fn(|c| {
            let bounds = self.curves[c].bounds;
            samples[c].clamp(bounds[0], bounds[1])
        });
        let reshape = |curve: &ShaderCurve, s: f32| {
            let above = curve.pivots.iter().flatten().filter(|&&p| s >= p).count();
            let piece = &curve.pieces[above.min(curve.bounds[2] as usize - 1)];
            let order = piece.poly[3];
            if order == 0.0 {
                return (piece.poly[2] * s + piece.poly[1]) * s + piece.poly[0];
            }
            let [a, b, c] = sig;
            let base = [a, b, c];
            let cross = [a * b, a * c, b * c, a * b * c];
            let mut value = piece.poly[0];
            for k in 0..order as usize {
                let p = k as i32 + 1;
                value += dot(&piece.mmr[2 * k][..3], &base.map(|v| v.powi(p)));
                value += dot(&piece.mmr[2 * k + 1], &cross.map(|v| v.powi(p)));
            }
            value
        };
        let ipt: [f32; 3] =
            std::array::from_fn(|c| reshape(&self.curves[c], sig[c]).clamp(0.0, 1.0));
        let lms = self.ipt_to_lms.map(|row| {
            let signal = (dot(&row[..3], &ipt) + row[3]).clamp(0.0, 1.0);
            pq_to_nits(signal)
        });
        self.lms_to_rgb.map(|row| dot(&row[..3], &lms).max(0.0))
    }
}

#[cfg(test)]
#[path = "tests/dovi.rs"]
mod tests;
