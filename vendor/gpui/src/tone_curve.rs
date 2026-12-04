//! Plays: Plays' own tone curves, which fit HDR to the screen where its
//! video gives no curves of its own or they aren't followed, for the HDR
//! shaders (see PLAYS.md). Plays' `crates/hdr` has the same curves
//! (`ToneCurve` there) and fits them the same way on the CPU, which Plays'
//! tests check against this to the bit.

use crate::shot_curve::{BLACK_NITS, pq_signal};
use crate::{GRADED_WHITE_NITS, ShotCurve};

/// Floats in a tone curve's shader parameters.
pub const TONE_CURVE_PARAMS: usize = 16;

/// HDR reference white (BT.2408), in nits: SDR white.
const REFERENCE_WHITE_NITS: f32 = 203.;

/// The peak taken for a video whose peak nothing says, in nits.
const UNKNOWN_PEAK_NITS: f32 = 1000.;

/// One of Plays' tone curves.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ToneCurve {
    /// ITU-R BT.2390's EETF in PQ, reference white SDR white.
    #[default]
    Bt2390,
    /// SMPTE ST 2094-10's curve with no shot's metadata, through black, the
    /// screen's middle and the video's peak, 100 nits SDR white.
    DolbyStatic,
    /// As `DolbyStatic`, reference white SDR white.
    DolbyStatic203,
    /// Left alone up to half the headroom, then Reinhard's curve to it at
    /// the video's peak.
    Reinhard,
}

impl ToneCurve {
    /// As a pixel buffer's `PlaysToneCurve` attachment says it: 1 for
    /// BT.2390, 2 and 3 for Dolby static at 100 and 203 nits, 4 for
    /// Reinhard's.
    pub fn number(self) -> u8 {
        match self {
            Self::Bt2390 => 1,
            Self::DolbyStatic => 2,
            Self::DolbyStatic203 => 3,
            Self::Reinhard => 4,
        }
    }

    /// The one `number` says.
    pub fn from_number(number: u8) -> Option<Self> {
        [
            Self::Bt2390,
            Self::DolbyStatic,
            Self::DolbyStatic203,
            Self::Reinhard,
        ]
        .into_iter()
        .find(|curve| curve.number() == number)
    }

    /// For the shaders, fitted under `headroom` over SDR white for a video
    /// whose peak is `peak_nits` where known, 1,000 nits where not, as
    /// Plays' `crates/hdr` fits it. What it is first: 1 for Reinhard's,
    /// then its knee as a share of the headroom; 2 for BT.2390's, then the
    /// video's peak as a PQ signal, the screen's black and peak and the
    /// spline's knee as signals relative to that, and SDR white in nits; 3
    /// for ST 2094-10's, then the rest of a shot's
    /// (`ShotCurve::shader_params`).
    pub fn shader_params(self, headroom: f32, peak_nits: Option<f32>) -> [f32; TONE_CURVE_PARAMS] {
        let peak = peak_nits.unwrap_or(UNKNOWN_PEAK_NITS);
        let mut params = [0.; TONE_CURVE_PARAMS];
        match self {
            Self::Reinhard => params[..2].copy_from_slice(&[1., 0.5]),
            Self::Bt2390 => {
                let peak = pq_signal(f64::from(peak));
                let top = pq_signal(f64::from(REFERENCE_WHITE_NITS * headroom)) / peak;
                params[..6].copy_from_slice(&[
                    2.,
                    peak as f32,
                    (pq_signal(BLACK_NITS) / peak) as f32,
                    top as f32,
                    (1.5 * top - 0.5).max(0.) as f32,
                    REFERENCE_WHITE_NITS,
                ]);
            }
            Self::DolbyStatic | Self::DolbyStatic203 => {
                let white = if self == Self::DolbyStatic {
                    GRADED_WHITE_NITS
                } else {
                    REFERENCE_WHITE_NITS
                };
                let display = white * headroom;
                let middle = (pq_signal(BLACK_NITS) + pq_signal(f64::from(display))) / 2.;
                let peak = pq_signal(f64::from(peak)) as f32;
                let shot = ShotCurve {
                    shot: [0., middle as f32, peak],
                    mastered: peak,
                    trims: [[0.; 6]; crate::SHOT_CURVE_TRIMS],
                    trim_count: 0,
                };
                params = shot.shader_params_under(display, white);
                params[0] = 3.;
            }
        }
        params
    }
}
