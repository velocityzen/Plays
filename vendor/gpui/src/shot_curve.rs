//! Plays: Dolby Vision's tone mapping curve for a shot (SMPTE ST 2094-10),
//! as Plays reads it from a frame's RPU, with the colorist's trims, fitted
//! to the screen it's drawn on, for the HDR shaders to follow rather than
//! their own curve (see PLAYS.md). Plays' `crates/hdr` fits it the same way
//! on the CPU, which Plays' tests check against this.

/// The most trims a curve has, each for a display.
pub const SHOT_CURVE_TRIMS: usize = 8;

/// Floats in a curve's bytes.
pub const SHOT_CURVE_FLOATS: usize = 5 + 6 * SHOT_CURVE_TRIMS;

/// Floats in a curve's shader parameters.
pub const SHOT_CURVE_PARAMS: usize = 16;

/// A screen's SDR white, in nits: Dolby's 100-nit display, which an SDR
/// screen is taken as.
pub const GRADED_WHITE_NITS: f32 = 100.;

/// A screen's black, in nits.
pub(crate) const BLACK_NITS: f64 = 0.005;

/// A 12-bit PQ code's step, the least the curve's anchors are apart.
const STEP: f64 = 1. / 4095.;

/// PQ's constants (SMPTE ST 2084), as Plays' `crates/hdr` has them.
const PQ_M1: f32 = 2610. / 16384.;
const PQ_M2: f32 = 2523. / 4096. * 128.;
const PQ_C1: f32 = 3424. / 4096.;
const PQ_C2: f32 = 2413. / 4096. * 32.;
const PQ_C3: f32 = 2392. / 4096. * 32.;
const PQ_PEAK_NITS: f32 = 10000.;

/// Dolby Vision's curve for a shot: its light and the trims for displays.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShotCurve {
    /// The shot's darkest, average and brightest, as PQ signals of each
    /// pixel's brightest channel.
    pub shot: [f32; 3],
    /// The peak of the display it was mastered on, as a PQ signal.
    pub mastered: f32,
    /// Trims for displays, the dimmest first: each its display's peak as a
    /// PQ signal, then its slope, offset, power, chroma weight and
    /// saturation gain. `trim_count` of them, the rest 0.
    pub trims: [[f32; 6]; SHOT_CURVE_TRIMS],
    /// How many `trims` it has: 0 to 8.
    pub trim_count: usize,
}

impl ShotCurve {
    /// As a pixel buffer's `PlaysShotCurve` attachment holds it: its shot,
    /// mastering peak, trim count and trims, as native-endian `f32`s.
    pub fn to_bytes(&self) -> [u8; SHOT_CURVE_FLOATS * 4] {
        let mut floats = [0.; SHOT_CURVE_FLOATS];
        floats[..5].copy_from_slice(&[
            self.shot[0],
            self.shot[1],
            self.shot[2],
            self.mastered,
            self.trim_count as f32,
        ]);
        for (floats, trim) in floats[5..].chunks_exact_mut(6).zip(&self.trims) {
            floats.copy_from_slice(trim);
        }
        let mut bytes = [0; SHOT_CURVE_FLOATS * 4];
        for (bytes, float) in bytes.chunks_exact_mut(4).zip(floats) {
            bytes.copy_from_slice(&float.to_ne_bytes());
        }
        bytes
    }

    /// As `to_bytes` made it, if it's a curve's.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != SHOT_CURVE_FLOATS * 4 {
            return None;
        }
        let mut floats = [0.; SHOT_CURVE_FLOATS];
        for (float, bytes) in floats.iter_mut().zip(bytes.chunks_exact(4)) {
            *float = f32::from_ne_bytes(bytes.try_into().ok()?);
        }
        let count = floats[4];
        let fits = (0. ..=SHOT_CURVE_TRIMS as f32).contains(&count)
            && count.fract() == 0.
            && floats.iter().all(|float| float.is_finite());
        fits.then(|| {
            let mut trims = [[0.; 6]; SHOT_CURVE_TRIMS];
            for (trim, floats) in trims.iter_mut().zip(floats[5..].chunks_exact(6)) {
                trim.copy_from_slice(floats);
            }
            Self {
                shot: [floats[0], floats[1], floats[2]],
                mastered: floats[3],
                trims,
                trim_count: count as usize,
            }
        })
    }

    /// For the shaders, fitted to a screen whose peak is `display_nits`,
    /// as Plays' `crates/hdr` fits it: 1; the shot's darkest and brightest
    /// signals, which signals outside are taken as; the curve's value at
    /// the darkest, then `c2` and `c3` of `(c1 + c2 u) / (1 + c3 u)`, `u`
    /// how far past the darkest a signal is; the screen's black and peak
    /// signals; the trims for the screen (slope, offset, power, chroma
    /// weight, saturation gain); the screen's peak relative to its SDR
    /// white; that white, Dolby's 100 nits; then a 0.
    pub fn shader_params(&self, display_nits: f32) -> [f32; SHOT_CURVE_PARAMS] {
        self.shader_params_under(display_nits, GRADED_WHITE_NITS)
    }

    /// As `shader_params`, for a screen whose SDR white is `white_nits`.
    pub(crate) fn shader_params_under(
        &self,
        display_nits: f32,
        white_nits: f32,
    ) -> [f32; SHOT_CURVE_PARAMS] {
        let [low, mid, high] = self.shot.map(f64::from);
        let black = pq_signal(BLACK_NITS);
        let peak = pq_signal(f64::from(display_nits)).max(black + 4. * STEP);
        // The anchors, strictly climbing, a step apart at least: the
        // shot's, then the screen's, the shot darkened halfway to the
        // screen's middle where its average is above it (Dolby's US
        // 9,961,237, equations 3 to 5). Each is kept under its upper bound
        // last: rounding may put its lower bound a hair above.
        let x1 = low.clamp(0., 1. - 2. * STEP);
        let x3 = high.max(x1 + 2. * STEP).min(1.);
        let x2 = mid.max(x1 + STEP).min(x3 - STEP);
        let shift = ((x2 - (black + peak) / 2.) / 2.).max(0.);
        let y1 = (x1 - shift).max(black).min(peak - 2. * STEP);
        let y3 = (x3 - shift).max(y1 + 2. * STEP).min(peak);
        let y2 = (x2 - shift).max(y1 + STEP).min(y3 - STEP);
        // Through (0, y1): c2 - c3 y = the slope from there to each other
        // anchor.
        let (u2, u3) = (x2 - x1, x3 - x1);
        let (s2, s3) = ((y2 - y1) / u2, (y3 - y1) / u3);
        let c3 = (s2 - s3) / (y3 - y2);
        let c2 = s2 + c3 * y2;
        let count = self.trim_count.min(SHOT_CURVE_TRIMS);
        let trims = trims_at(&self.trims[..count], f64::from(self.mastered), peak);
        let mut params = [0.; SHOT_CURVE_PARAMS];
        params[..8].copy_from_slice(&[
            1.,
            x1 as f32,
            x3 as f32,
            y1 as f32,
            c2 as f32,
            c3 as f32,
            black as f32,
            peak as f32,
        ]);
        params[8..13].copy_from_slice(&trims);
        params[13] = (pq_nits(peak) / f64::from(white_nits)) as f32;
        params[14] = white_nits;
        params
    }
}

/// The trims for a display whose peak is the PQ signal `target`: those for
/// the displays either side of it mixed by its signal, the dimmest's below
/// all, and above all eased to none at the peak it was mastered on, if
/// that's brighter.
fn trims_at(trims: &[[f32; 6]], mastered: f64, target: f64) -> [f32; 5] {
    const NONE: [f64; 5] = [1., 0., 1., 0., 0.];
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
        let t = ((target - last_at) / (mastered - last_at)).min(1.);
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
    let y = (nits / f64::from(PQ_PEAK_NITS)).clamp(0., 1.).powf(m1);
    ((c1 + c2 * y) / (1. + c3 * y)).powf(m2)
}

/// PQ's EOTF in f64: a signal in 0..=1 to nits.
fn pq_nits(signal: f64) -> f64 {
    let [m1, m2, c1, c2, c3] = [PQ_M1, PQ_M2, PQ_C1, PQ_C2, PQ_C3].map(f64::from);
    let p = signal.clamp(0., 1.).powf(1. / m2);
    f64::from(PQ_PEAK_NITS) * ((p - c1).max(0.) / (c2 - c3 * p)).powf(1. / m1)
}
