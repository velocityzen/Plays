//! The tone curves for video that has no curves of its own.
//!
//! [`ToneCurve`] lists the curves of this crate. [`ToneMapping`] selects
//! between them and the curves in the metadata of the video. The shaders
//! follow a curve through [`ToneCurve::params`].

use serde::{Deserialize, Serialize};

#[cfg(feature = "frames")]
use crate::Tables;
use crate::shot::{BLACK_NITS, fit_under, pq_signal};
use crate::{
    CmVersion, GRADED_WHITE_NITS, KNEE, REFERENCE_WHITE_NITS, ShotFit, nits_to_pq, pq_to_nits,
};

/// The number of values that [`ToneCurve::params`] returns.
pub const TONE_PARAMS: usize = 32;

/// The peak that a tone curve uses if the peak of the video is not known, in
/// nits.
pub const UNKNOWN_PEAK_NITS: f32 = 1000.0;

/// Steps in a curve's table, over PQ signals.
#[cfg(feature = "frames")]
const TABLE_STEPS: usize = 4096;

/// A tone curve that does not come from the metadata of the video.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ToneCurve {
    /// The EETF of ITU-R BT.2390, which works on PQ signals.
    ///
    /// An EETF (electrical-electrical transfer function) converts one signal
    /// to another. Signals below a knee do not change. From there, a spline
    /// leads to the peak of the screen, which it reaches at the peak of the
    /// video. SDR white is 203 nits.
    #[default]
    #[serde(rename = "bt2390")]
    Bt2390,
    /// The curve of SMPTE ST 2094-10, without the metadata of a shot.
    ///
    /// It works on PQ signals, and goes through black, the middle of the
    /// screen range, and the peak of the video. SDR white is 100 nits, as
    /// Dolby grades it.
    #[serde(rename = "dolby-static")]
    DolbyStatic,
    /// The same curve as [`DolbyStatic`](Self::DolbyStatic), with an SDR white
    /// of 203 nits.
    #[serde(rename = "dolby-static-203")]
    DolbyStatic203,
    /// The Reinhard curve of [`tone_curve`](crate::tone_curve).
    ///
    /// Brightness up to half of the headroom does not change. From there, the
    /// curve leads to the headroom, which it reaches at the peak of the video.
    #[serde(rename = "reinhard")]
    Reinhard,
}

impl ToneCurve {
    /// All curves, in the order in which a user steps through them.
    pub const ALL: [Self; 4] = [
        Self::Bt2390,
        Self::DolbyStatic,
        Self::DolbyStatic203,
        Self::Reinhard,
    ];

    /// Returns the name to show to a user.
    pub fn name(self) -> &'static str {
        match self {
            Self::Bt2390 => "BT.2390",
            Self::DolbyStatic => "Dolby static",
            Self::DolbyStatic203 => "Dolby static, 203 nits",
            Self::Reinhard => "Reinhard",
        }
    }

    /// Returns the name for settings, commands and the command line.
    pub fn key(self) -> &'static str {
        match self {
            Self::Bt2390 => "bt2390",
            Self::DolbyStatic => "dolby-static",
            Self::DolbyStatic203 => "dolby-static-203",
            Self::Reinhard => "reinhard",
        }
    }

    /// Returns the curve with this [`key`](Self::key), or `None` if there is
    /// none.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|curve| curve.key() == key)
    }

    /// Fits the curve to a screen.
    ///
    /// `headroom` is the peak of the screen relative to its SDR white.
    /// `peak_nits` is the peak of the video. If it is `None`, the curve uses
    /// [`UNKNOWN_PEAK_NITS`]. The result for [`Reinhard`](Self::Reinhard) does
    /// not depend on either value.
    pub fn fitted(self, headroom: f32, peak_nits: Option<f32>) -> Fit {
        let peak = peak_nits.unwrap_or(UNKNOWN_PEAK_NITS);
        match self {
            Self::Bt2390 => Fit::Bt2390(Bt2390::new(peak, REFERENCE_WHITE_NITS * headroom)),
            Self::DolbyStatic => Fit::Shot(dolby_static(peak, GRADED_WHITE_NITS, headroom)),
            Self::DolbyStatic203 => Fit::Shot(dolby_static(peak, REFERENCE_WHITE_NITS, headroom)),
            Self::Reinhard => Fit::Reinhard(KNEE),
        }
    }

    /// Returns the parameters for the shaders, fitted to a screen.
    ///
    /// This is the same as [`fitted`](Self::fitted), followed by
    /// [`Fit::params`].
    pub fn params(self, headroom: f32, peak_nits: Option<f32>) -> [f32; TONE_PARAMS] {
        self.fitted(headroom, peak_nits).params()
    }
}

/// The choice of tone curves for a video.
///
/// The default uses the curves of the video, and [`ToneCurve::Bt2390`] where
/// it has none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ToneMapping {
    /// Whether to use the curves in the metadata of the video.
    ///
    /// Dolby Vision has a curve for each shot, and HDR10+ has one for each
    /// scene. If a video has both, the Dolby Vision curve applies.
    pub own: bool,
    /// The curve for pictures without their own curve, or for all pictures if
    /// `own` is `false`.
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

/// A [`ToneCurve`] that is fitted to a screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fit {
    /// The Reinhard curve, with the start of its roll-off as a share of the
    /// headroom.
    Reinhard(f32),
    /// The curve of ITU-R BT.2390.
    Bt2390(Bt2390),
    /// The curve of SMPTE ST 2094-10, with the SDR white of the screen.
    Shot(ShotFit),
}

impl Fit {
    /// Returns the parameters for the shaders.
    ///
    /// The first value is the type of the curve. The values after it depend on
    /// the type:
    ///
    /// - 1 is Reinhard, followed by the start of the roll-off.
    /// - 2 is BT.2390, followed by the values of [`Bt2390::params`].
    /// - 3 is ST 2094-10, followed by the values of [`ShotFit::params`]
    ///   without the first one.
    ///
    /// All other values are 0.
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

/// The EETF of ITU-R BT.2390-11 (section 5.4.1), fitted to a screen.
///
/// It converts signals from the peak of a video to the peak of a screen.
/// `black`, `top` and `knee` are PQ signals divided by `peak`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bt2390 {
    /// The peak of the video, as a PQ signal.
    pub peak: f32,
    /// The black of the screen, relative to `peak`.
    pub black: f32,
    /// The peak of the screen, relative to `peak`.
    pub top: f32,
    /// The start of the spline, relative to `peak` and not below 0.
    pub knee: f32,
    /// The SDR white of the screen, in nits.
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

    /// Returns the parameters for the shaders: `peak`, `black`, `top`, `knee`
    /// and `white`.
    pub fn params(&self) -> [f32; 5] {
        [self.peak, self.black, self.top, self.knee, self.white]
    }

    /// Fits a brightness to the screen.
    ///
    /// The input is relative to an SDR white of 203 nits. The result is
    /// relative to the SDR white of the screen.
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
