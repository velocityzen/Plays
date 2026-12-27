//! Combines the two layers of a Dolby Vision profile 7 picture.
//!
//! The RPU of each picture contains curves for the base layer, and factors for
//! the enhancement layer. The curves map the samples of the base layer to a
//! higher precision. The factors turn the samples of the enhancement layer
//! into a residual, which is a correction that is added to the mapped samples.
//!
//! The calculation follows ETSI GS CCM 001, clause 5.4. It uses integers as
//! the standard does, with one exception. The polynomials with several
//! components (MMR), which map the chroma, use floating point numbers, because
//! integers are too slow for 4K video. The filters of annex B enlarge an
//! enhancement layer with half the size.
//!
//! The standard does not say clearly which weights reduce the luma to the size
//! of the chroma for MMR. This module uses the weights 1, 2 and 1 across, and
//! equal weights down.

use ffmpeg::ffi;
use ffmpeg::frame;
use ffmpeg::util::color;
use ffmpeg::util::format::Pixel;
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::sys;

use crate::rows;
use crate::{Error, Layer, Result};

/// Bits a composed sample has.
const OUT_DEPTH: u32 = 10;
/// Bits each layer's samples have: Blu-rays' both, and all the frames
/// read here (`Planes`) have.
const DEPTH: u32 = 10;

/// One piece of a component's mapping.
#[derive(Clone, Copy, Debug)]
enum Piece {
    /// Coefficients of x⁰, x¹ and x², up to `order`, in fixed point.
    Polynomial {
        order: usize,
        coefficients: [i64; 3],
    },
    Mmr(Mmr),
}

/// Multivariate multiple regression over all three components, each a
/// code over 2^bit depth, to the third power.
#[derive(Clone, Copy, Debug)]
struct Mmr {
    constant: f32,
    /// Per power: the weights of s₀, s₁, s₂, s₀s₁, s₀s₂, s₁s₂, s₀s₁s₂;
    /// none past its order.
    coefficients: [[f32; 7]; 3],
}

impl Mmr {
    /// The mapped value of components `[a, b, c]`: 16 bits.
    #[inline(always)]
    fn map(&self, [a, b, c]: [f32; 3]) -> u16 {
        let first = [a, b, c, a * b, a * c, b * c, a * b * c];
        let second = first.map(|t| t * t);
        let third: [f32; 7] = std::array::from_fn(|k| second[k] * first[k]);
        let dot = |w: &[f32; 7], t: &[f32; 7]| w.iter().zip(t).map(|(w, t)| w * t).sum::<f32>();
        let [w1, w2, w3] = &self.coefficients;
        let value = self.constant + dot(w1, &first) + dot(w2, &second) + dot(w3, &third);
        (value * 65536.0).clamp(0.0, 65535.0) as u16
    }
}

/// A component's mapping: pieces between pivots, which are base layer codes.
#[derive(Clone, Debug)]
struct Curve {
    pivots: Vec<i64>,
    pieces: Vec<Piece>,
}

impl Curve {
    /// The spec's pivot index (clause 5.4.2.2), of a code clamped to the
    /// pieces there are: the last one takes the last pivot itself.
    fn piece(&self, s: i64) -> &Piece {
        let inner = &self.pivots[1..self.pivots.len() - 1];
        let index = inner.iter().take_while(|&&pivot| s >= pivot).count();
        &self.pieces[index]
    }

    fn clamp(&self, s: i64) -> i64 {
        s.clamp(self.pivots[0], self.pivots[self.pivots.len() - 1])
    }

    fn is_polynomial(&self) -> bool {
        self.pieces
            .iter()
            .all(|piece| matches!(piece, Piece::Polynomial { .. }))
    }
}

/// How a component's enhancement layer is dequantized, in fixed point.
#[derive(Clone, Copy, Debug)]
struct Nlq {
    offset: i64,
    in_max: i64,
    slope: i64,
    threshold: i64,
}

/// Composes pictures as the RPU of one frame describes.
///
/// To make a composer is slow, because it calculates tables for all sample
/// values. Use [`Composing`] to keep it for the next frames.
#[derive(Clone, Debug)]
pub struct Composer {
    bl_depth: u32,
    el_depth: u32,
    /// Bits of fraction the coefficients have.
    denom: u32,
    curves: [Curve; 3],
    /// Each curve's first and last pivot, which MMR clamps each code to.
    ranges: [(i64, i64); 3],
    /// Each component's mapping of every base layer code, for those that
    /// are polynomials all through: luma always, chroma usually not.
    mapped: [Option<Vec<u16>>; 3],
    nlq: [Nlq; 3],
    /// Each component's residual for every enhancement layer code.
    residuals: [Vec<i32>; 3],
    peak_nits: Option<f32>,
    /// What of the RPU it's of, which another frame's may say again.
    made_of: Box<(sys::RpuDataHeader, sys::DataMapping)>,
}

impl Composer {
    /// Creates a composer from the RPU of a frame.
    ///
    /// FFmpeg attaches the RPU to the frame of the layer that contains it.
    /// Returns `None` if `frame` has no RPU, or if this crate does not support
    /// its method. The supported method is the one of Blu-ray discs: two
    /// 10-bit layers, and a linear residual with a dead zone.
    pub fn of(frame: &frame::Video) -> Option<Self> {
        Self::of_rpu(&ffmpeg_safe::rpu(frame)?)
    }

    fn of_rpu(rpu: &ffmpeg_safe::Rpu) -> Option<Self> {
        let mut composer = Self::new(rpu.header, rpu.mapping, rpu.color)?;
        composer.peak_nits = ::hdr::rpu_peak(rpu);
        Some(composer)
    }

    /// Returns `true` if the enhancement layer changes the picture.
    ///
    /// This is the case for a full enhancement layer (FEL). The residual of a
    /// minimal one (MEL) is always 0.
    pub fn changes_picture(&self) -> bool {
        self.residuals
            .iter()
            .flatten()
            .any(|&residual| residual != 0)
    }

    /// Whether it composes as `rpu` says, but for the peak.
    fn is_of(&self, rpu: &ffmpeg_safe::Rpu) -> bool {
        *self.made_of == (rpu.header.clone(), rpu.mapping.clone())
    }

    fn new(
        header: &sys::RpuDataHeader,
        mapping: &sys::DataMapping,
        color: &sys::ColorMetadata,
    ) -> Option<Self> {
        let (bl_depth, el_depth, denom) = (
            u32::from(header.bl_bit_depth),
            u32::from(header.el_bit_depth),
            u32::from(header.coef_log2_denom),
        );
        if header.disable_residual_flag != 0
            || mapping.mapping_color_space != 0
            || mapping.nlq_method_idc != sys::NLQ_LINEAR_DZ
            || (mapping.num_x_partitions, mapping.num_y_partitions) != (1, 1)
            || (bl_depth, el_depth) != (DEPTH, DEPTH)
            || denom > 32
        {
            return None;
        }
        let curves: [Curve; 3] = std::array::from_fn(|c| curve(&mapping.curves[c], denom));
        if curves.iter().any(|curve| curve.pieces.is_empty()) || !curves[0].is_polynomial() {
            return None;
        }
        let mapped = std::array::from_fn(|c| {
            let curve = &curves[c];
            curve.is_polynomial().then(|| {
                (0..1i64 << bl_depth)
                    .map(|s| match *curve.piece(s) {
                        Piece::Polynomial {
                            order,
                            coefficients,
                        } => polynomial(curve.clamp(s), order, &coefficients, bl_depth, denom),
                        Piece::Mmr(_) => unreachable!("the curve is polynomial"),
                    })
                    .collect()
            })
        });
        // Past any coefficient FFmpeg would parse, and far from overflowing.
        let fixed = |v: u64| i64::try_from(v).unwrap_or(i64::MAX).min(1 << 40);
        let nlq = mapping.nlq.map(|p| Nlq {
            offset: i64::from(p.nlq_offset),
            in_max: fixed(p.vdr_in_max),
            slope: fixed(p.linear_deadzone_slope),
            threshold: fixed(p.linear_deadzone_threshold),
        });
        let residuals = nlq.map(|nlq| {
            (0..1i64 << el_depth)
                .map(|e| dequantize(e, nlq, el_depth, denom))
                .collect()
        });
        let ranges = curves
            .each_ref()
            .map(|curve| (curve.pivots[0], curve.pivots[curve.pivots.len() - 1]));
        Some(Self {
            bl_depth,
            el_depth,
            denom,
            curves,
            ranges,
            mapped,
            nlq,
            residuals,
            peak_nits: ::hdr::mastered_peak(color),
            made_of: Box::new((header.clone(), mapping.clone())),
        })
    }

    /// Composes the two layers of one picture and writes the result to `out`.
    ///
    /// Both layers must be 10-bit 4:2:0 frames in main memory. The enhancement
    /// layer must have the size of the base layer, or half its width and
    /// height. Use the same `out` for each picture. The function then uses its
    /// memory again, unless the size changes or another reference to the frame
    /// exists.
    ///
    /// The result is an HDR10 frame in the format `YUV420P10LE`, with BT.2020
    /// colors, the PQ curve and limited range. It has the times and the
    /// metadata of `base`, with two differences. If the RPU contains the peak
    /// brightness of the mastering display, the result has that peak. The RPU
    /// itself is not included, except for the tone curve of the shot.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotTenBit`] or [`Error::Sizes`] if the layers do not
    /// have the correct format or size. Returns [`Error::NoMemory`] if FFmpeg
    /// cannot allocate the frame or its metadata.
    pub fn compose(
        &self,
        base: &frame::Video,
        enhancement: &frame::Video,
        out: &mut frame::Video,
    ) -> Result<()> {
        let bl = Planes::of(base).ok_or(Error::NotTenBit(Layer::Base))?;
        let el = Planes::of(enhancement).ok_or(Error::NotTenBit(Layer::Enhancement))?;
        let size = (bl.0[0].width, bl.0[0].height);
        let upscale = match (el.0[0].width, el.0[0].height) {
            el_size if el_size == size => false,
            (width, height) if (2 * width, 2 * height) == size => true,
            enhancement => {
                return Err(Error::Sizes {
                    enhancement,
                    base: size,
                });
            }
        };
        let (width, height) = (base.width(), base.height());
        // SAFETY: reading a flag of a valid frame.
        let writable = unsafe { ffi::av_frame_is_writable(out.as_mut_ptr()) != 0 };
        if out.format() != Pixel::YUV420P10LE
            || (out.width(), out.height()) != (width, height)
            || !writable
        {
            *out = frame::Video::new(Pixel::YUV420P10LE, width, height);
        }
        for c in 0..3 {
            let width = bl.0[c].width;
            let layer = Codes::of(&el.0[c]);
            let (plane, stride) = ffmpeg_safe::plane_mut(out, c)
                .ok_or(Error::NoMemory("the composed frame's planes"))?;
            rows::in_rows_with(plane, stride, Rows::default, |rows, y, row| {
                if upscale {
                    enhancement_row_upscaled(&layer, c > 0, y, width, rows);
                } else {
                    enhancement_row_as_is(&layer, y, width, rows);
                }
                self.mapped_row(&bl, c, y, rows);
                let (row, _) = row[..width * 2].as_chunks_mut::<2>();
                for ((out, &v), &e) in row.iter_mut().zip(&rows.mapped).zip(&rows.enhancement) {
                    *out = reconstruct(v, self.residual(c, e)).to_le_bytes();
                }
            });
        }
        self.tag(base, out)
    }

    /// Row `y` of component `c`'s mapped base layer, into `rows.mapped`:
    /// 16-bit values.
    fn mapped_row(&self, bl: &Planes, c: usize, y: usize, rows: &mut Rows) {
        let Rows {
            own,
            other,
            top,
            bottom,
            scaled,
            mapped,
            ..
        } = rows;
        bl.0[c].row(y, own);
        mapped.clear();
        if let Some(table) = &self.mapped[c] {
            let last = table.len() - 1;
            mapped.extend(own.iter().map(|&s| table[usize::from(s).min(last)]));
            return;
        }
        // MMR, over chroma: luma comes down to chroma's size.
        bl.0[3 - c].row(y, other);
        let luma = &bl.0[0];
        luma.row(2 * y, top);
        luma.row((2 * y + 1).min(luma.height - 1), bottom);
        let curve = &self.curves[c];
        let samples = own
            .iter()
            .zip(other.iter())
            .enumerate()
            .map(|(x, (&own, &other))| {
                let s0 = downsampled_luma(top, bottom, x);
                let (s1, s2) = if c == 1 { (own, other) } else { (other, own) };
                [s0, i64::from(s1), i64::from(s2)]
            });
        // Usually one piece, of MMR, all along: a row at a time, which
        // vectorizes.
        let [Piece::Mmr(mmr)] = &curve.pieces[..] else {
            mapped.extend(samples.map(|samples| self.map(curve, samples, c)));
            return;
        };
        scaled.clear();
        scaled.extend(samples.map(|samples| self.scaled(samples)));
        mapped.extend(scaled.iter().map(|&samples| mmr.map(samples)));
    }

    /// MMR's samples: each code clamped to its curve, over 2^bit depth.
    fn scaled(&self, samples: [i64; 3]) -> [f32; 3] {
        let scale = 1.0 / (1u32 << self.bl_depth) as f32;
        std::array::from_fn(|k| {
            let (low, high) = self.ranges[k];
            samples[k].clamp(low, high) as f32 * scale
        })
    }

    /// Chroma component `c`'s sample mapped by its curve's piece, MMR or
    /// not, from all three components' `samples`.
    fn map(&self, curve: &Curve, samples: [i64; 3], c: usize) -> u16 {
        let own = samples[c];
        let piece = match &curve.pieces[..] {
            [only] => only,
            _ => curve.piece(own),
        };
        match piece {
            Piece::Polynomial {
                order,
                coefficients,
            } => polynomial(
                curve.clamp(own),
                *order,
                coefficients,
                self.bl_depth,
                self.denom,
            ),
            Piece::Mmr(mmr) => mmr.map(self.scaled(samples)),
        }
    }

    /// Component `c`'s residual for an enhancement layer code, which an
    /// upscaled one can be past the largest of.
    fn residual(&self, c: usize, e: u16) -> i32 {
        self.residuals[c]
            .get(usize::from(e))
            .copied()
            .unwrap_or_else(|| dequantize(i64::from(e), self.nlq[c], self.el_depth, self.denom))
    }

    /// Give the composed frame the base layer's timing and an HDR10
    /// frame's tags and peak, without the RPU, which it has been composed
    /// by, but for Dolby Vision's curve for its shot, which it may still
    /// be tone mapped by: an RPU of that alone (`ShotCurve::attach`).
    fn tag(&self, base: &frame::Video, out: &mut frame::Video) -> Result<()> {
        let shot_curve = ::hdr::ShotCurve::of(base);
        // SAFETY: both frames are valid; the composed one's side data and
        // metadata are freed before the base layer's are copied over, which
        // FFmpeg merges into what's there, so none is kept from a frame
        // before.
        unsafe {
            let raw = out.as_mut_ptr();
            ffi::av_frame_side_data_free(&mut (*raw).side_data, &mut (*raw).nb_side_data);
            ffi::av_dict_free(&mut (*raw).metadata);
            if ffi::av_frame_copy_props(raw, base.as_ptr()) < 0 {
                return Err(Error::NoMemory("a composed frame's side data"));
            }
            for kind in [
                ffi::AVFrameSideDataType::AV_FRAME_DATA_DOVI_METADATA,
                ffi::AVFrameSideDataType::AV_FRAME_DATA_DOVI_RPU_BUFFER,
            ] {
                ffi::av_frame_remove_side_data(raw, kind);
            }
        }
        out.set_color_space(color::Space::BT2020NCL);
        out.set_color_primaries(color::Primaries::BT2020);
        out.set_color_transfer_characteristic(color::TransferCharacteristic::SMPTE2084);
        out.set_color_range(color::Range::MPEG);
        if let Some(nits) = self.peak_nits {
            // The base layer's HDR10 metadata tells of the base layer's
            // peak; the composed picture's is the master's.
            // SAFETY: as above.
            unsafe {
                for kind in [
                    ffi::AVFrameSideDataType::AV_FRAME_DATA_CONTENT_LIGHT_LEVEL,
                    ffi::AVFrameSideDataType::AV_FRAME_DATA_MASTERING_DISPLAY_METADATA,
                ] {
                    ffi::av_frame_remove_side_data(out.as_mut_ptr(), kind);
                }
            }
            if !::hdr::attach_peak(out, nits) {
                return Err(Error::NoMemory("a frame's peak"));
            }
        }
        if let Some(curve) = &shot_curve
            && !curve.attach(out)
        {
            return Err(Error::NoMemory("a frame's Dolby Vision RPU"));
        }
        Ok(())
    }
}

/// Keeps the [`Composer`] of the last frame for the next one.
///
/// The RPU often stays the same for a shot or for the full video. The composer
/// is made again only if it changes.
#[derive(Default)]
pub struct Composing(Option<Composer>);

impl Composing {
    /// Returns the composer for the RPU of a frame.
    ///
    /// Returns `None` in the same cases as [`Composer::of`].
    pub fn of(&mut self, frame: &frame::Video) -> Option<&Composer> {
        let rpu = ffmpeg_safe::rpu(frame)?;
        match &mut self.0 {
            Some(kept) if kept.is_of(&rpu) => kept.peak_nits = ::hdr::rpu_peak(&rpu),
            kept => *kept = Composer::of_rpu(&rpu),
        }
        self.0.as_ref()
    }
}

/// A component's mapping from FFmpeg's, whose coefficients have `denom`
/// bits of fraction, with no pieces if it makes no sense.
fn curve(curve: &sys::ReshapingCurve, denom: u32) -> Curve {
    let pivots = usize::from(curve.num_pivots);
    if !(2..=curve.pivots.len()).contains(&pivots) {
        return Curve {
            pivots: vec![0, 0],
            pieces: Vec::new(),
        };
    }
    let pieces = (0..pivots - 1)
        .map(|i| {
            if curve.mapping_idc[i] == sys::MAPPING_MMR {
                let real = |c: i64| (c as f64 / (1u64 << denom) as f64) as f32;
                let order = usize::from(curve.mmr_order[i]);
                Piece::Mmr(Mmr {
                    constant: real(curve.mmr_constant[i]),
                    coefficients: std::array::from_fn(|k| {
                        if k < order {
                            curve.mmr_coef[i][k].map(real)
                        } else {
                            [0.0; 7]
                        }
                    }),
                })
            } else {
                Piece::Polynomial {
                    order: usize::from(curve.poly_order[i]).min(2),
                    coefficients: curve.poly_coef[i],
                }
            }
        })
        .collect();
    Curve {
        pivots: curve.pivots[..pivots]
            .iter()
            .map(|&p| i64::from(p))
            .collect(),
        pieces,
    }
}

/// A base layer code `s`, clamped to its curve, mapped by a polynomial
/// (clause 5.4.2.3.2): 16 bits.
fn polynomial(s: i64, order: usize, coefficients: &[i64; 3], bl_depth: u32, denom: u32) -> u16 {
    // Wider than the spec's 64 bits, for coefficients no encoder makes.
    let (mut power, mut shift, mut sum) = (1i128, 20i32, 0i128);
    for &c in &coefficients[..=order] {
        sum += i128::from(c) * (power << shift);
        power *= i128::from(s);
        shift -= bl_depth as i32;
    }
    (sum.max(0) >> (4 + denom)).min(0xffff) as u16
}

/// An enhancement layer code dequantized: linear, with a dead zone around
/// the offset (clause 5.4.3.2), in the mapped base layer's 16-bit units.
fn dequantize(e: i64, nlq: Nlq, el_depth: u32, denom: u32) -> i32 {
    let difference = e - nlq.offset;
    if difference == 0 {
        return 0;
    }
    let sign = difference.signum();
    let spread = ((difference << 1) - sign) << (10 - el_depth);
    let limit = nlq.in_max << (11 - el_depth);
    let dq = (spread * nlq.slope + (nlq.threshold << (11 - el_depth)) * sign).clamp(-limit, limit);
    let shift = denom as i32 - 5 - el_depth as i32;
    let r = if shift >= 0 {
        dq >> shift
    } else {
        dq << -shift
    };
    r.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

/// The mapped base layer and its residual made one sample of the master
/// (clause 5.4.3.3), rounded to `OUT_DEPTH` bits.
fn reconstruct(mapped: u16, residual: i32) -> u16 {
    let h = i64::from(mapped) + i64::from(residual);
    let h = (h + (1 << (15 - OUT_DEPTH))) >> (16 - OUT_DEPTH);
    h.clamp(0, (1 << OUT_DEPTH) - 1) as u16
}

/// Luma at chroma sample `x` of the rows of luma `top` and `bottom` it
/// lies between: the three across around it, [1 2 1], in both rows.
fn downsampled_luma(top: &[u16], bottom: &[u16], x: usize) -> i64 {
    let last = top.len() - 1;
    let (left, middle, right) = (
        (2 * x).saturating_sub(1).min(last),
        (2 * x).min(last),
        (2 * x + 1).min(last),
    );
    let column =
        |row: &[u16]| i64::from(row[left]) + 2 * i64::from(row[middle]) + i64::from(row[right]);
    (column(top) + column(bottom) + 4) >> 3
}

/// The vertical filters of annex B: per output row parity, the taps as
/// offsets from the input row and weights, and the bits they sum to.
const LUMA_DOWN: [[(isize, i32); 4]; 2] = [
    [(-2, -3), (-1, 29), (0, 111), (1, -9)],
    [(-1, -9), (0, 111), (1, 29), (2, -3)],
];
const LUMA_DOWN_BITS: u32 = 7;
const CHROMA_DOWN: [[(isize, i32); 2]; 2] = [[(-1, 64), (0, 192)], [(0, 192), (1, 64)]];
const CHROMA_DOWN_BITS: u32 = 8;
/// Annex B's horizontal filter, for the sample between input samples n and
/// n + 1, over n - 3 to n + 4; the even ones are the input's own.
const ACROSS: [i32; 8] = [22, 94, -524, 2456, 2456, -524, 94, 22];
const ACROSS_BITS: u32 = 12;

/// Row `y` of an enhancement layer component as big as the base layer, as
/// it is, `width` codes, into `rows.enhancement`; past its last row, its
/// last.
fn enhancement_row_as_is(plane: &Codes, y: usize, width: usize, rows: &mut Rows) {
    let row = &mut rows.enhancement;
    row.clear();
    row.extend_from_slice(plane.row(y.min(plane.height - 1)));
    row.resize(width, 0);
}

/// Row `y` of an enhancement layer component half the base layer's size,
/// doubled each way by annex B's filters, down first, then across, `width`
/// codes, into `rows.enhancement`. Samples past an edge are the edge's.
fn enhancement_row_upscaled(plane: &Codes, chroma: bool, y: usize, width: usize, rows: &mut Rows) {
    let source = |offset: isize| {
        let row = (y / 2) as isize + offset;
        plane.row(row.clamp(0, plane.height as isize - 1) as usize)
    };
    let parity = y % 2;
    let (taps, bits): (&[(isize, i32)], u32) = if chroma {
        (&CHROMA_DOWN[parity], CHROMA_DOWN_BITS)
    } else {
        (&LUMA_DOWN[parity], LUMA_DOWN_BITS)
    };
    // Down, with the samples past each end the end's, for the filter
    // across.
    let (before, after) = (3, 4);
    let down = &mut rows.down;
    down.clear();
    down.resize(before + plane.width + after, 0);
    for &(offset, weight) in taps {
        for (sum, &sample) in down[before..].iter_mut().zip(source(offset)) {
            *sum += weight * i32::from(sample);
        }
    }
    for sum in &mut down[before..before + plane.width] {
        *sum = i32::from(clip((*sum + (1 << (bits - 1))) >> bits));
    }
    let (first, last) = (down[before], down[before + plane.width - 1]);
    down[..before].fill(first);
    down[before + plane.width..].fill(last);
    let row = &mut rows.enhancement;
    row.clear();
    row.resize(width, 0);
    for (pair, window) in row.chunks_mut(2).zip(down.windows(ACROSS.len())) {
        // The sample itself, then the one between it and the next.
        pair[0] = window[before] as u16;
        if let Some(between) = pair.get_mut(1) {
            let sum: i32 = ACROSS.iter().zip(window).map(|(w, s)| w * s).sum();
            *between = clip((sum + (1 << (ACROSS_BITS - 1))) >> ACROSS_BITS);
        }
    }
}

/// What composing a row takes, kept from one row to the next of a band's,
/// so none is allocated for each: thousands a frame at 4K.
#[derive(Default)]
struct Rows {
    /// The component's base layer codes, and for MMR, the other chroma's
    /// and the rows of luma above and below.
    own: Vec<u16>,
    other: Vec<u16>,
    top: Vec<u16>,
    bottom: Vec<u16>,
    /// MMR's samples, before they're mapped.
    scaled: Vec<[f32; 3]>,
    /// The base layer, mapped.
    mapped: Vec<u16>,
    /// The enhancement layer's codes, and the sums of its filter down
    /// where it's upscaled.
    enhancement: Vec<u16>,
    down: Vec<i32>,
}

fn clip(value: i32) -> u16 {
    value.clamp(0, 0xffff) as u16
}

/// One component's samples in a frame's memory.
#[derive(Clone, Copy)]
struct Plane<'a> {
    data: &'a [u8],
    stride: usize,
    width: usize,
    height: usize,
    /// Samples from one of this component's to the next: 2 where chroma
    /// is interleaved.
    step: usize,
    /// Where its first is, in samples.
    first: usize,
    /// Bits the code is above the sample's bottom: P010's are its top 10.
    shift: u32,
}

impl Plane<'_> {
    /// Row `y`'s codes, into `out`.
    fn row(&self, y: usize, out: &mut Vec<u16>) {
        out.resize(self.width, 0);
        self.read(y, out);
    }

    /// Row `y`'s codes, as many as `out` holds.
    fn read(&self, y: usize, out: &mut [u16]) {
        let row = &self.data[y * self.stride..];
        for (x, out) in out.iter_mut().enumerate() {
            let i = 2 * (x * self.step + self.first);
            *out = u16::from_le_bytes([row[i], row[i + 1]]) >> self.shift;
        }
    }
}

/// One component's codes, all of them.
struct Codes {
    codes: Vec<u16>,
    width: usize,
    height: usize,
}

impl Codes {
    fn of(plane: &Plane) -> Self {
        Self {
            codes: rows::rows(plane.width, plane.height, |y, out| plane.read(y, out)),
            width: plane.width,
            height: plane.height,
        }
    }

    fn row(&self, y: usize) -> &[u16] {
        &self.codes[y * self.width..][..self.width]
    }
}

/// A frame's three components, if it is 10-bit 4:2:0 in memory, stored
/// top down.
struct Planes<'a>([Plane<'a>; 3]);

impl<'a> Planes<'a> {
    fn of(frame: &'a frame::Video) -> Option<Self> {
        let (width, height) = (frame.width() as usize, frame.height() as usize);
        let (chroma_width, chroma_height) = (width.div_ceil(2), height.div_ceil(2));
        let plane = |index: usize, width, height, step, first, shift| {
            let (data, stride) = ffmpeg_safe::plane(frame, index)?;
            Some(Plane {
                data,
                stride,
                width,
                height,
                step,
                first,
                shift,
            })
        };
        let planes_in = match frame.format() {
            Pixel::YUV420P10LE => 3,
            Pixel::P010LE => 2,
            _ => return None,
        };
        if width == 0 || height == 0 || frame.planes() < planes_in {
            return None;
        }
        let planes = match frame.format() {
            Pixel::YUV420P10LE => [
                plane(0, width, height, 1, 0, 0)?,
                plane(1, chroma_width, chroma_height, 1, 0, 0)?,
                plane(2, chroma_width, chroma_height, 1, 0, 0)?,
            ],
            Pixel::P010LE => [
                plane(0, width, height, 1, 0, 6)?,
                plane(1, chroma_width, chroma_height, 2, 0, 6)?,
                plane(1, chroma_width, chroma_height, 2, 1, 6)?,
            ],
            _ => return None,
        };
        Some(Self(planes))
    }
}

#[cfg(test)]
#[path = "tests/compose.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/compose_properties.rs"]
mod properties;
