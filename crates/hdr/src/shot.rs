//! Dolby Vision's own tone mapping for a shot (SMPTE ST 2094-10), from a
//! frame's RPU: a curve in PQ through three anchors, the shot's darkest,
//! average and brightest (its level 1, moved by level 3's offsets), each
//! taken to a screen's as Dolby's US 9,961,237 places them; then the
//! colorist's trims for that screen (levels 2 and 8), interpolated between
//! the displays they were made for, as Dolby's US 12,573,352 applies them;
//! then their saturation, as ST 2094-10's equation 9. A level 1 out of
//! order, or whose brightest is under the least Dolby's tools give it,
//! makes no curve: the frame is fitted as one without. A screen's SDR white
//! is the 100 nits Dolby's trims are graded for. vendor/gpui fits it under
//! the headroom it draws with, for the shaders' prelude to follow
//! (`ShotFit::params`).

#[cfg(feature = "frames")]
use ffmpeg_next::frame;
#[cfg(feature = "frames")]
use ffmpeg_safe::sys;

#[cfg(feature = "frames")]
use crate::{BT709_LUMA, Tables, Transfer};
use crate::{PQ_C1, PQ_C2, PQ_C3, PQ_M1, PQ_M2, PQ_PEAK_NITS, REFERENCE_WHITE_NITS, pq_to_nits};

/// The most trims a curve keeps, each for a display.
pub const MOST_TRIMS: usize = 8;

/// A screen's SDR white, in nits: Dolby's 100-nit display, which an SDR
/// screen is taken as.
pub const GRADED_WHITE_NITS: f32 = 100.0;

/// Floats in a fitted curve's shader parameters.
pub const SHOT_PARAMS: usize = 16;

/// A screen's black, in nits.
pub(crate) const BLACK_NITS: f64 = 0.005;

/// A 12-bit PQ code's step, the least the anchors are apart.
const STEP: f64 = 1.0 / 4095.0;

/// A 12-bit code that leaves a trim or offset as it is.
const NEUTRAL: u16 = 2048;

/// The least Dolby Vision's tools give a shot's brightest, a 12-bit PQ
/// code: 100 nits, as dovi_tool clamps the levels it makes.
#[cfg(feature = "frames")]
const BRIGHTEST_AT_LEAST: u16 = 2081;

/// Steps in a fitted curve's table, over PQ signals.
#[cfg(feature = "frames")]
pub(crate) const TABLE_STEPS: usize = 4096;

/// The peaks of the displays level 8 names by number, in nits, as Dolby's
/// tools number them; level 10 says any others'.
#[cfg(feature = "frames")]
const PRESET_TARGETS: [(&[u8], f64); 7] = [
    (&[1], 100.0),
    (&[16, 18, 21], 48.0),
    (&[42], 108.0),
    (&[24, 25], 300.0),
    (&[27, 28], 600.0),
    (&[48, 49], 1000.0),
    (&[37, 38], 2000.0),
];

/// A colorist's trims of a shot for a display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Trim {
    /// The display's peak, a 12-bit PQ code.
    pub target: u16,
    /// Its slope, offset, power, chroma weight and saturation gain, each a
    /// 12-bit code, 2048 leaving it be.
    pub codes: [u16; 5],
}

impl Trim {
    /// The display's peak as a PQ signal, then the slope, offset, power,
    /// chroma weight and saturation gain (ETSI TS 103 572 §4.3).
    pub fn values(&self) -> [f32; 6] {
        let [slope, offset, power, chroma, saturation] = self.codes.map(|c| f32::from(c) / 4096.0);
        [
            f32::from(self.target) / 4095.0,
            slope + 0.5,
            offset - 0.5,
            power + 0.5,
            chroma - 0.5,
            saturation - 0.5,
        ]
    }
}

/// Dolby Vision's curve for a shot, as a frame's RPU gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShotCurve {
    /// The shot's darkest, average and brightest (its level 1), 12-bit PQ
    /// codes of each pixel's brightest channel.
    pub level1: [u16; 3],
    /// Level 3's offsets to them, 12-bit codes, 2048 moving none.
    pub level3: [u16; 3],
    /// The peak of the display it was mastered on, a 12-bit PQ code.
    pub mastered: u16,
    /// Trims for displays, the dimmest first: `count` of them.
    trims: [Trim; MOST_TRIMS],
    count: usize,
}

impl ShotCurve {
    /// A curve of these levels and trims: the trims sorted, the dimmest
    /// display first, only the first for each display and as many as it
    /// keeps, none for a display of no light.
    pub fn new(level1: [u16; 3], level3: [u16; 3], mastered: u16, trims: &[Trim]) -> Self {
        let mut kept = [Trim {
            target: 0,
            codes: [NEUTRAL; 5],
        }; MOST_TRIMS];
        let mut count = 0;
        for trim in trims {
            if count == MOST_TRIMS || trim.target == 0 {
                continue;
            }
            if kept[..count].iter().all(|kept| kept.target != trim.target) {
                kept[count] = *trim;
                count += 1;
            }
        }
        kept[..count].sort_by_key(|trim| trim.target);
        Self {
            level1,
            level3,
            mastered,
            trims: kept,
            count,
        }
    }

    /// `frame`'s, as its RPU gives it, if it gives a shot's level 1 that
    /// keeps the rules (`keeps_the_rules`) and the frame isn't HLG, which
    /// Dolby Vision's curves aren't for. Level 2's trims come before level
    /// 8's for the same display, whose peak level 8 names by number: a
    /// preset's, else as a level 10 of that number says.
    #[cfg(feature = "frames")]
    pub fn of(frame: &frame::Video) -> Option<Self> {
        if Transfer::of(frame) == Some(Transfer::Hlg) {
            return None;
        }
        let rpu = ffmpeg_safe::rpu(frame)?;
        let level1 = rpu
            .level1
            .filter(|l1| keeps_the_rules([l1.min_pq, l1.avg_pq, l1.max_pq]))?;
        let level3 = rpu
            .block::<sys::DmLevel3>()
            .map_or([NEUTRAL; 3], |offsets| {
                [
                    offsets.min_pq_offset,
                    offsets.avg_pq_offset,
                    offsets.max_pq_offset,
                ]
            });
        let level2 = rpu.blocks::<sys::DmLevel2>().map(|trim| Trim {
            target: trim.target_max_pq,
            codes: [
                trim.trim_slope,
                trim.trim_offset,
                trim.trim_power,
                trim.trim_chroma_weight,
                trim.trim_saturation_gain,
            ],
        });
        let level8 = rpu.blocks::<sys::DmLevel8>().filter_map(|trim| {
            let index = trim.target_display_index;
            let preset = PRESET_TARGETS
                .iter()
                .find(|(indices, _)| indices.contains(&index))
                .map(|&(_, nits)| (pq_signal(nits) * 4095.0).round() as u16);
            let target = preset.or_else(|| {
                rpu.blocks::<sys::DmLevel10>()
                    .find(|display| display.target_display_index == index)
                    .map(|display| display.target_max_pq)
            })?;
            Some(Trim {
                target,
                codes: [
                    trim.trim_slope,
                    trim.trim_offset,
                    trim.trim_power,
                    trim.trim_chroma_weight,
                    trim.trim_saturation_gain,
                ],
            })
        });
        let trims: Vec<Trim> = level2.chain(level8).collect();
        Some(Self::new(
            [level1.min_pq, level1.avg_pq, level1.max_pq],
            level3,
            rpu.color.source_max_pq,
            &trims,
        ))
    }

    /// Its trims, the dimmest display first.
    pub fn trims(&self) -> &[Trim] {
        &self.trims[..self.count]
    }

    /// The shot's darkest, average and brightest as PQ signals, level 3's
    /// offsets (in -1..=1) added.
    pub fn signals(&self) -> [f32; 3] {
        let mut signals = [0.0; 3];
        for (signal, (&code, &offset)) in
            signals.iter_mut().zip(self.level1.iter().zip(&self.level3))
        {
            *signal = (f32::from(code) / 4095.0 + f32::from(offset) / 2048.0 - 1.0).clamp(0.0, 1.0);
        }
        signals
    }

    /// The peak of the display it was mastered on, as a PQ signal.
    pub fn mastered_signal(&self) -> f32 {
        f32::from(self.mastered) / 4095.0
    }

    /// Fitted to a screen whose peak is `display` nits.
    pub fn fitted(&self, display: f32) -> ShotFit {
        let trims: Vec<[f32; 6]> = self.trims().iter().map(Trim::values).collect();
        fit(self.signals(), self.mastered_signal(), &trims, display)
    }

    /// Put it on `frame` as an RPU of these levels and trims, all level 2's,
    /// for a picture read back from the GPU, for `of` to find again: its
    /// header, mapping and colors zero but the mastering display's peak.
    /// False if FFmpeg had no memory for it.
    #[must_use]
    #[cfg(feature = "frames")]
    pub fn attach(&self, frame: &mut frame::Video) -> bool {
        // SAFETY: all-zero is valid for these plain structs.
        let header: sys::RpuDataHeader = unsafe { std::mem::zeroed() };
        // SAFETY: as above.
        let mapping: Box<sys::DataMapping> = Box::new(unsafe { std::mem::zeroed() });
        // SAFETY: as above.
        let mut color: sys::ColorMetadata = unsafe { std::mem::zeroed() };
        color.source_max_pq = self.mastered;
        let [min_pq, avg_pq, max_pq] = self.level1;
        let [min_pq_offset, avg_pq_offset, max_pq_offset] = self.level3;
        let mut blocks = vec![
            Block::L1(sys::DmLevel1 {
                min_pq,
                max_pq,
                avg_pq,
            }),
            Block::L3(sys::DmLevel3 {
                min_pq_offset,
                max_pq_offset,
                avg_pq_offset,
            }),
        ];
        blocks.extend(self.trims().iter().map(|trim| {
            let [slope, offset, power, chroma, saturation] = trim.codes;
            Block::L2(sys::DmLevel2 {
                target_max_pq: trim.target,
                trim_slope: slope,
                trim_offset: offset,
                trim_power: power,
                trim_chroma_weight: chroma,
                trim_saturation_gain: saturation,
                ms_weight: -1,
            })
        }));
        attach_rpu(frame, &header, &mapping, &color, &blocks)
    }
}

/// Whether a shot's level 1, its darkest, average and brightest as 12-bit PQ
/// codes, is in order, its brightest no less than Dolby Vision's tools give
/// it; a shot's curve isn't made of one that isn't.
#[cfg(feature = "frames")]
fn keeps_the_rules([darkest, average, brightest]: [u16; 3]) -> bool {
    darkest <= average && average <= brightest && (BRIGHTEST_AT_LEAST..=4095).contains(&brightest)
}

/// A shot's curve fitted to a screen, from a PQ signal of a pixel's
/// brightest channel to the screen's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShotFit {
    /// The shot's darkest and brightest, as PQ signals: signals outside
    /// them are taken as them.
    pub source: [f32; 2],
    /// The curve's at the shot's darkest, then `c2` and `c3` of
    /// `(c1 + c2 u) / (1 + c3 u)`, `u` how far past the darkest a signal
    /// is: ST 2094-10's curve, worked out from its first anchor, so it has
    /// one wherever its anchors climb.
    pub coefficients: [f32; 3],
    /// The screen's black and peak, as PQ signals.
    pub target: [f32; 2],
    /// The trims for the screen: slope, offset, power, chroma weight and
    /// saturation gain.
    pub trims: [f32; 5],
    /// The screen's peak relative to its SDR white.
    pub peak_light: f32,
    /// The screen's SDR white, in nits.
    pub white: f32,
}

impl ShotFit {
    /// A PQ signal of a pixel's brightest channel, fitted and trimmed: a
    /// PQ signal of the screen's.
    pub fn signal(&self, x: f32) -> f32 {
        let [low, high] = self.source;
        let [c1, c2, c3] = self.coefficients;
        let [black, peak] = self.target;
        let [slope, offset, power, ..] = self.trims;
        let u = x.clamp(low, high) - low;
        let y = ((c1 + c2 * u) / (1.0 + c3 * u)).clamp(black, peak);
        let range = peak - black;
        let trimmed = (slope * (y - black) / range + offset)
            .clamp(0.0, 1.0)
            .powf(power);
        black + trimmed * range
    }

    /// Light relative to SDR white, as the shaders have it (203 nits),
    /// fitted to the screen relative to its SDR white (Dolby's 100 nits, as
    /// `fit` fits it), before saturation.
    pub fn light(&self, light: f32) -> f32 {
        let x = crate::nits_to_pq(light * REFERENCE_WHITE_NITS);
        pq_to_nits(self.signal(x)) / self.white
    }

    /// For the shaders: 1; the shot's darkest and brightest signals; the
    /// curve's coefficients; the screen's black and peak signals; the
    /// trims; the screen's peak relative to its SDR white; that white, in
    /// nits; then a 0.
    pub fn params(&self) -> [f32; SHOT_PARAMS] {
        let mut params = [0.0; SHOT_PARAMS];
        params[0] = 1.0;
        params[1..3].copy_from_slice(&self.source);
        params[3..6].copy_from_slice(&self.coefficients);
        params[6..8].copy_from_slice(&self.target);
        params[8..13].copy_from_slice(&self.trims);
        params[13] = self.peak_light;
        params[14] = self.white;
        params
    }
}

/// A shot of `shot`'s darkest, average and brightest PQ signals, mastered
/// at a peak of `mastered`, with `trims` (each its display's peak signal,
/// then its values, the dimmest first), fitted to a screen whose peak is
/// `display` nits, its SDR white Dolby's 100. In f64 from the f32s given.
pub fn fit(shot: [f32; 3], mastered: f32, trims: &[[f32; 6]], display: f32) -> ShotFit {
    fit_under(shot, mastered, trims, display, GRADED_WHITE_NITS)
}

/// As `fit`, to a screen whose SDR white is `white` nits.
pub(crate) fn fit_under(
    shot: [f32; 3],
    mastered: f32,
    trims: &[[f32; 6]],
    display: f32,
    white: f32,
) -> ShotFit {
    let [low, mid, high] = shot.map(f64::from);
    let black = pq_signal(BLACK_NITS);
    let peak = pq_signal(f64::from(display)).max(black + 4.0 * STEP);
    // The anchors, strictly climbing, a step apart at least: the shot's,
    // then the screen's, the shot darkened halfway to the screen's middle
    // where its average is above it (US 9,961,237, equations 3 to 5).
    // (Each kept under its upper bound last: rounding may put its lower
    // bound a hair above.)
    let x1 = low.clamp(0.0, 1.0 - 2.0 * STEP);
    let x3 = high.max(x1 + 2.0 * STEP).min(1.0);
    let x2 = mid.max(x1 + STEP).min(x3 - STEP);
    let shift = ((x2 - (black + peak) / 2.0) / 2.0).max(0.0);
    let y1 = (x1 - shift).max(black).min(peak - 2.0 * STEP);
    let y3 = (x3 - shift).max(y1 + 2.0 * STEP).min(peak);
    let y2 = (x2 - shift).max(y1 + STEP).min(y3 - STEP);
    // Through (0, y1): c2 - c3 y = the slope from there to each other
    // anchor.
    let (u2, u3) = (x2 - x1, x3 - x1);
    let (s2, s3) = ((y2 - y1) / u2, (y3 - y1) / u3);
    let c3 = (s2 - s3) / (y3 - y2);
    let c2 = s2 + c3 * y2;
    ShotFit {
        source: [x1 as f32, x3 as f32],
        coefficients: [y1 as f32, c2 as f32, c3 as f32],
        target: [black as f32, peak as f32],
        trims: trims_at(trims, f64::from(mastered), peak),
        peak_light: (pq_nits(peak) / f64::from(white)) as f32,
        white,
    }
}

/// The trims for a display whose peak is the PQ signal `target`: those for
/// the displays either side of it mixed by its signal, the dimmest's below
/// all, and above all eased to none at the peak it was mastered on, if
/// that's brighter.
fn trims_at(trims: &[[f32; 6]], mastered: f64, target: f64) -> [f32; 5] {
    const NONE: [f64; 5] = [1.0, 0.0, 1.0, 0.0, 0.0];
    let values = |trim: &[f32; 6]| -> (f64, [f64; 5]) {
        (
            f64::from(trim[0]),
            std::array::from_fn(|i| f64::from(trim[i + 1])),
        )
    };
    let mix = |a: [f64; 5], b: [f64; 5], t: f64| -> [f32; 5] {
        std::array::from_fn(|i| (a[i] + (b[i] - a[i]) * t) as f32)
    };
    let (Some(first), Some(last)) = (trims.first(), trims.last()) else {
        return NONE.map(|v| v as f32);
    };
    let (first_at, first) = values(first);
    let (last_at, last) = values(last);
    if target <= first_at {
        return first.map(|v| v as f32);
    }
    if target >= last_at {
        if mastered <= last_at {
            return last.map(|v| v as f32);
        }
        let t = ((target - last_at) / (mastered - last_at)).min(1.0);
        return mix(last, NONE, t);
    }
    let above = trims
        .iter()
        .position(|trim| f64::from(trim[0]) > target)
        .unwrap_or(trims.len() - 1);
    let (below_at, below) = values(&trims[above - 1]);
    let (above_at, above) = values(&trims[above]);
    mix(below, above, (target - below_at) / (above_at - below_at))
}

/// PQ's inverse EOTF in f64: nits to a signal in 0..=1.
pub(crate) fn pq_signal(nits: f64) -> f64 {
    let [m1, m2, c1, c2, c3] = [PQ_M1, PQ_M2, PQ_C1, PQ_C2, PQ_C3].map(f64::from);
    let y = (nits / f64::from(PQ_PEAK_NITS)).clamp(0.0, 1.0).powf(m1);
    ((c1 + c2 * y) / (1.0 + c3 * y)).powf(m2)
}

/// PQ's EOTF in f64: a signal in 0..=1 to nits.
fn pq_nits(signal: f64) -> f64 {
    let [m1, m2, c1, c2, c3] = [PQ_M1, PQ_M2, PQ_C1, PQ_C2, PQ_C3].map(f64::from);
    let p = signal.clamp(0.0, 1.0).powf(1.0 / m2);
    f64::from(PQ_PEAK_NITS) * ((p - c1).max(0.0) / (c2 - c3 * p)).powf(1.0 / m1)
}

/// A shot's curve fitted to an SDR screen, for the CPU: a pixel's
/// brightest channel looked up by its PQ signal in a table rather than
/// worked out for each pixel, then its saturation.
#[cfg(feature = "frames")]
pub(crate) struct ShotTable {
    tables: &'static Tables,
    /// Light relative to the screen's SDR white at each step of PQ signal.
    steps: Box<[f32]>,
    /// The chroma weight and saturation gain.
    chroma: f32,
    saturation: f32,
    /// The screen's peak relative to its SDR white.
    peak: f32,
}

#[cfg(feature = "frames")]
impl ShotTable {
    /// `curve` fitted to an SDR screen.
    pub(crate) fn new(curve: &ShotCurve) -> Self {
        let fitted = curve.fitted(GRADED_WHITE_NITS);
        let steps = (0..=TABLE_STEPS)
            .map(|step| {
                let x = step as f32 / TABLE_STEPS as f32;
                pq_to_nits(fitted.signal(x)) / GRADED_WHITE_NITS
            })
            .collect();
        let [.., chroma, saturation] = fitted.trims;
        Self {
            tables: Tables::get(),
            steps,
            chroma,
            saturation,
            peak: fitted.peak_light,
        }
    }

    /// BT.709 light relative to SDR white (203 nits), fitted, relative to
    /// the screen's (100 nits).
    #[inline(always)]
    pub(crate) fn tone(&self, rgb: [f32; 3]) -> [f32; 3] {
        let brightest = rgb[0].max(rgb[1]).max(rgb[2]);
        if brightest <= 0.0 {
            return rgb;
        }
        let at = self.tables.pq_signal(brightest * REFERENCE_WHITE_NITS) * TABLE_STEPS as f32;
        let at = at.clamp(0.0, TABLE_STEPS as f32);
        let step = (at as usize).min(TABLE_STEPS - 1);
        let past = at - step as f32;
        let light = self.steps[step] + (self.steps[step + 1] - self.steps[step]) * past;
        let fitted = rgb.map(|c| c * (light / brightest));
        saturated(fitted, self.chroma, self.saturation, self.peak)
    }
}

/// `rgb`, BT.709 light, its saturation changed as ST 2094-10's equation 9
/// says: each channel times `(1 + chroma) channel / luminance` to the power
/// of `saturation`, no more than `peak`; channels of no light, and pixels,
/// left as they are.
#[cfg(feature = "frames")]
#[inline(always)]
pub(crate) fn saturated(rgb: [f32; 3], chroma: f32, saturation: f32, peak: f32) -> [f32; 3] {
    if saturation == 0.0 {
        return rgb;
    }
    let [r, g, b] = BT709_LUMA;
    let luminance = r * rgb[0] + g * rgb[1] + b * rgb[2];
    if luminance <= 0.0 {
        return rgb;
    }
    rgb.map(|c| {
        let ratio = (1.0 + chroma) * c / luminance;
        if ratio > 0.0 {
            (c * ratio.powf(saturation)).min(peak)
        } else {
            c
        }
    })
}

/// An extension block of an RPU. Only tests make levels 8 and 10.
#[cfg(feature = "frames")]
#[derive(Clone, Copy, Debug)]
pub enum Block {
    L1(sys::DmLevel1),
    L2(sys::DmLevel2),
    L3(sys::DmLevel3),
    #[cfg(any(test, feature = "testing"))]
    L8(sys::DmLevel8),
    #[cfg(any(test, feature = "testing"))]
    L10(sys::DmLevel10),
}

/// Give `frame` an RPU of these parts and extension blocks, in order, as
/// FFmpeg's side data has it, as big as FFmpeg makes it. False if FFmpeg
/// had no memory for it, or there are more blocks than an RPU has.
#[must_use]
#[cfg(feature = "frames")]
pub(crate) fn attach_rpu(
    frame: &mut frame::Video,
    header: &sys::RpuDataHeader,
    mapping: &sys::DataMapping,
    color: &sys::ColorMetadata,
    blocks: &[Block],
) -> bool {
    let Ok(num_ext_blocks) = i32::try_from(blocks.len()) else {
        return false;
    };
    if blocks.len() > sys::MAX_EXT_BLOCKS {
        return false;
    }
    let Some((placed, bytes)) = ffmpeg_safe::add_dovi_metadata(frame) else {
        return false;
    };
    let metadata = sys::DoviMetadata {
        num_ext_blocks,
        ..placed
    };
    let at = |index: usize| placed.ext_block_offset + placed.ext_block_size * index;
    put(bytes, 0, &metadata)
        && put(bytes, placed.header_offset, header)
        && put(bytes, placed.mapping_offset, mapping)
        && put(bytes, placed.color_offset, color)
        && blocks
            .iter()
            .enumerate()
            .all(|(index, block)| match *block {
                Block::L1(value) => put(bytes, at(index), &sys::DmData::new(value)),
                Block::L2(value) => put(bytes, at(index), &sys::DmData::new(value)),
                Block::L3(value) => put(bytes, at(index), &sys::DmData::new(value)),
                #[cfg(any(test, feature = "testing"))]
                Block::L8(value) => put(bytes, at(index), &sys::DmData::new(value)),
                #[cfg(any(test, feature = "testing"))]
                Block::L10(value) => put(bytes, at(index), &sys::DmData::new(value)),
            })
}

/// Put `value`'s bytes at `offset` in `bytes`, if it's within them.
#[cfg(feature = "frames")]
fn put<T>(bytes: &mut [u8], offset: usize, value: &T) -> bool {
    let Some(into) = offset
        .checked_add(size_of::<T>())
        .and_then(|end| bytes.get_mut(offset..end))
    else {
        return false;
    };
    // SAFETY: `value`'s bytes, any padding among them too, copied as they
    // are, byte by byte, so placed anywhere; they're read back as a `T`,
    // never as bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(
            std::ptr::from_ref(value).cast::<u8>(),
            into.as_mut_ptr(),
            into.len(),
        );
    }
    true
}

#[cfg(test)]
#[path = "tests/shot.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/shot_samples.rs"]
mod samples;

#[cfg(test)]
#[path = "tests/shot_properties.rs"]
mod properties;
