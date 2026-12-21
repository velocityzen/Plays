//! The crate's own tone curves, which fit HDR to a screen where its video gives
//! no curves of its own or they aren't followed (`ToneCurve`), and which
//! of them, or the video's own, pictures are fitted by (`ToneMapping`).
//! The shaders' prelude follows them by their parameters
//! (`ToneCurve::params`), which vendor/gpui and the stream server hand it.

use serde::{Deserialize, Serialize};

#[cfg(feature = "frames")]
use crate::Tables;
use crate::shot::{BLACK_NITS, fit_under, pq_signal};
use crate::{
    CmVersion, GRADED_WHITE_NITS, KNEE, REFERENCE_WHITE_NITS, ShotFit, nits_to_pq, pq_to_nits,
};

/// Floats in a tone curve's shader parameters.
pub const TONE_PARAMS: usize = 32;

/// The peak taken for a video whose peak nothing says, in nits, by the
/// curves that fit one to the screen's.
pub const UNKNOWN_PEAK_NITS: f32 = 1000.0;

/// Steps in a curve's table, over PQ signals.
#[cfg(feature = "frames")]
const TABLE_STEPS: usize = 4096;

/// One of the crate's own tone curves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ToneCurve {
    /// ITU-R BT.2390's EETF in PQ: left alone up to a knee, then a spline
    /// to the screen's peak at the video's; HDR's reference white (203
    /// nits) is SDR white.
    #[default]
    #[serde(rename = "bt2390")]
    Bt2390,
    /// SMPTE ST 2094-10's curve, as Dolby Vision's for a shot, with no
    /// shot's metadata: in PQ through black, the screen's middle and the
    /// video's peak; 100 nits, as Dolby grades, is SDR white.
    #[serde(rename = "dolby-static")]
    DolbyStatic,
    /// As `DolbyStatic`, reference white's 203 nits SDR white.
    #[serde(rename = "dolby-static-203")]
    DolbyStatic203,
    /// Left alone up to half the headroom, then Reinhard's curve to it at
    /// the video's peak (`tone_curve`).
    #[serde(rename = "reinhard")]
    Reinhard,
}

impl ToneCurve {
    /// Every one, in the order they're gone through.
    pub const ALL: [Self; 4] = [
        Self::Bt2390,
        Self::DolbyStatic,
        Self::DolbyStatic203,
        Self::Reinhard,
    ];

    /// Its name, as a person reads it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Bt2390 => "BT.2390",
            Self::DolbyStatic => "Dolby static",
            Self::DolbyStatic203 => "Dolby static, 203 nits",
            Self::Reinhard => "Reinhard",
        }
    }

    /// Its name in settings, commands and on the command line.
    pub fn key(self) -> &'static str {
        match self {
            Self::Bt2390 => "bt2390",
            Self::DolbyStatic => "dolby-static",
            Self::DolbyStatic203 => "dolby-static-203",
            Self::Reinhard => "reinhard",
        }
    }

    /// The one `key` names.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|curve| curve.key() == key)
    }

    /// The one after it, the first after the last.
    pub fn next(self) -> Self {
        let at = Self::ALL
            .iter()
            .position(|&curve| curve == self)
            .unwrap_or(0);
        Self::ALL[(at + 1) % Self::ALL.len()]
    }

    /// Fitted under `headroom` over SDR white, for a video whose peak is
    /// `peak_nits` where that's known.
    pub fn fitted(self, headroom: f32, peak_nits: Option<f32>) -> Fit {
        let peak = peak_nits.unwrap_or(UNKNOWN_PEAK_NITS);
        match self {
            Self::Bt2390 => Fit::Bt2390(Bt2390::new(peak, REFERENCE_WHITE_NITS * headroom)),
            Self::DolbyStatic => Fit::Shot(dolby_static(peak, GRADED_WHITE_NITS, headroom)),
            Self::DolbyStatic203 => Fit::Shot(dolby_static(peak, REFERENCE_WHITE_NITS, headroom)),
            Self::Reinhard => Fit::Reinhard(KNEE),
        }
    }

    /// For the shaders, fitted under `headroom` for a video whose peak is
    /// `peak_nits` where known (`Fit::params`).
    pub fn params(self, headroom: f32, peak_nits: Option<f32>) -> [f32; TONE_PARAMS] {
        self.fitted(headroom, peak_nits).params()
    }
}

/// How pictures' HDR is fitted to a screen: by their video's own curves,
/// where it gives them and `own` says (Dolby Vision's for each shot, else
/// HDR10+'s for each scene), else by `curve`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ToneMapping {
    pub own: bool,
    pub curve: ToneCurve,
}

impl Default for ToneMapping {
    /// The video's own curves, else BT.2390.
    fn default() -> Self {
        Self {
            own: true,
            curve: ToneCurve::default(),
        }
    }
}

/// A tone curve fitted to a screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// Reinhard's past this share of the headroom, to the video's peak.
    Reinhard(f32),
    Bt2390(Bt2390),
    /// ST 2094-10's, its SDR white the screen's.
    Shot(ShotFit),
}

impl Fit {
    /// For the shaders: what it is, 1 for Reinhard's, 2 for BT.2390's, 3
    /// for ST 2094-10's; then Reinhard's knee, BT.2390's parameters
    /// (`Bt2390::params`), or the rest of ST 2094-10's (`ShotFit::params`).
    pub fn params(&self) -> [f32; TONE_PARAMS] {
        let mut params = [0.0; TONE_PARAMS];
        match self {
            Self::Reinhard(knee) => params[..2].copy_from_slice(&[1.0, *knee]),
            Self::Bt2390(curve) => {
                params[0] = 2.0;
                params[1..6].copy_from_slice(&curve.params());
            }
            Self::Shot(fit) => {
                params = fit.params();
                params[0] = 3.0;
            }
        }
        params
    }
}

/// BT.2390's EETF (ITU-R BT.2390-11, 5.4.1) in PQ, from a video's peak to a
/// screen's, as signals relative to the video's peak's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bt2390 {
    /// The video's peak as a PQ signal: what signals are relative to.
    pub peak: f32,
    /// The screen's black and peak.
    pub black: f32,
    pub top: f32,
    /// Where the spline to the screen's peak starts, 0 at least.
    pub knee: f32,
    /// The screen's SDR white, in nits.
    pub white: f32,
}

impl Bt2390 {
    /// From a video whose peak is `peak` nits to a screen whose peak is
    /// `display` nits, SDR white reference white. In f64 from the f32s
    /// given.
    fn new(peak: f32, display: f32) -> Self {
        let peak = pq_signal(f64::from(peak));
        let top = pq_signal(f64::from(display)) / peak;
        Self {
            peak: peak as f32,
            black: (pq_signal(BLACK_NITS) / peak) as f32,
            top: top as f32,
            knee: (1.5 * top - 0.5).max(0.0) as f32,
            white: REFERENCE_WHITE_NITS,
        }
    }

    /// The video's peak, the screen's black and peak, the knee, then SDR
    /// white in nits.
    pub fn params(&self) -> [f32; 5] {
        [self.peak, self.black, self.top, self.knee, self.white]
    }

    /// Light relative to SDR white (203 nits), fitted, relative to the
    /// screen's SDR white.
    pub fn light(&self, light: f32) -> f32 {
        let e1 = nits_to_pq(light * REFERENCE_WHITE_NITS) / self.peak;
        let e2 = if e1 < self.knee {
            e1
        } else if e1 < 1.0 {
            // Hermite's spline from the knee, its slope 1, to the screen's
            // peak, its slope 0.
            let t = (e1 - self.knee) / (1.0 - self.knee);
            let (t2, t3) = (t * t, t * t * t);
            (2.0 * t3 - 3.0 * t2 + 1.0) * self.knee
                + (t3 - 2.0 * t2 + t) * (1.0 - self.knee)
                + (-2.0 * t3 + 3.0 * t2) * self.top
        } else {
            self.top
        };
        let e2 = e2.min(self.top);
        // Black raised to the screen's.
        let e3 = e2 + self.black * (1.0 - e2).max(0.0).powi(4);
        pq_to_nits(e3 * self.peak) / self.white
    }
}

/// ST 2094-10's curve through black, the middle of a screen whose SDR
/// white is `white` nits and whose headroom over it is `headroom`, and a
/// video's peak of `peak` nits, as mastered there; no trims.
fn dolby_static(peak: f32, white: f32, headroom: f32) -> ShotFit {
    let display = white * headroom;
    let middle = (pq_signal(BLACK_NITS) + pq_signal(f64::from(display))) / 2.0;
    let peak = pq_signal(f64::from(peak)) as f32;
    fit_under(
        CmVersion::V2_9,
        [0.0, middle as f32, peak],
        peak,
        &[],
        display,
        white,
    )
}

/// A fitted curve for the CPU: the light it gives looked up by a pixel's
/// brightest channel's PQ signal in a table rather than worked out for each
/// pixel.
#[cfg(feature = "frames")]
pub(crate) struct LightTable {
    tables: &'static Tables,
    /// Light relative to the screen's SDR white at each step of PQ signal.
    steps: Box<[f32]>,
}

#[cfg(feature = "frames")]
impl LightTable {
    /// Of `fitted`, from light relative to SDR white (203 nits) to light
    /// relative to the screen's.
    pub(crate) fn new(fitted: impl Fn(f32) -> f32) -> Self {
        let steps = (0..=TABLE_STEPS)
            .map(|step| fitted(pq_to_nits(step as f32 / TABLE_STEPS as f32) / REFERENCE_WHITE_NITS))
            .collect();
        Self {
            tables: Tables::get(),
            steps,
        }
    }

    /// Light relative to SDR white (203 nits), fitted, relative to the
    /// screen's SDR white.
    #[inline(always)]
    pub(crate) fn tone(&self, light: f32) -> f32 {
        let at = self.tables.pq_signal(light * REFERENCE_WHITE_NITS) * TABLE_STEPS as f32;
        let at = at.clamp(0.0, TABLE_STEPS as f32);
        let step = (at as usize).min(TABLE_STEPS - 1);
        let past = at - step as f32;
        self.steps[step] + (self.steps[step + 1] - self.steps[step]) * past
    }
}

#[cfg(test)]
#[path = "tests/profile.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/profile_properties.rs"]
mod properties;
