//! The tone curve of HDR10+ for a scene (SMPTE ST 2094-40).
//!
//! The curve maps the light of the scene to the light of a display. It is a
//! straight line from black to a knee, and a Bézier curve from there to the
//! peak. The metadata gives the curve for a display with one peak.
//! [`SceneCurve::fitted`] adapts it to another screen, as Annex B of the
//! standard describes. The shaders follow it through [`SceneCurve::params`].

#[cfg(feature = "frames")]
use ffmpeg_next::{ffi, frame};
#[cfg(feature = "frames")]
use ffmpeg_safe::sys;

use crate::REFERENCE_WHITE_NITS;
#[cfg(feature = "frames")]
use crate::hdr10_plus_peak;

/// The maximum number of control points between the ends of a curve.
pub const MAX_ANCHORS: usize = 15;

/// Under half of HDR10+'s least step, a knee is at black.
const MIN_KNEE: f32 = 0.5 / 4095.0;

/// Steps in a curve's table, over the scene's light up to its peak.
#[cfg(feature = "frames")]
const TABLE_STEPS: usize = 4096;

/// The number of values that [`SceneCurve::params`] returns.
pub const SCENE_PARAMS: usize = 20;

/// The HDR10+ tone curve of a scene, as the metadata gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneCurve {
    /// The peak of the display that the curve was made for, in nits.
    ///
    /// It is not above the peak of the scene.
    pub target: f32,
    /// The peak of the scene in nits, where the curve ends.
    pub peak: f32,
    /// The point where the straight line ends and the Bézier curve starts.
    ///
    /// The first value is a share of the scene peak, and is less than 1. The
    /// second value is a share of the display peak.
    pub knee: [f32; 2],
    /// The control points of the Bézier curve between its ends, as shares of
    /// the display peak.
    ///
    /// Only the first `count` values are in use. The others are 0.
    pub anchors: [f32; MAX_ANCHORS],
    /// The number of control points in `anchors`, from 1 to [`MAX_ANCHORS`].
    pub count: usize,
}

impl SceneCurve {
    /// Creates a curve for a display and a scene with these peaks, in nits.
    ///
    /// The function limits `target` to `peak`, and the knee and the anchors to
    /// the range from 0 to 1. If the knee is closer to black than half a step
    /// of HDR10+, it becomes black.
    ///
    /// Returns `None` in these cases:
    ///
    /// - There are no anchors, or more than [`MAX_ANCHORS`].
    /// - The knee is at the scene peak or above it.
    /// - A peak is not above 0.
    /// - A value is not finite.
    pub fn new(target: f32, peak: f32, knee: [f32; 2], anchors: &[f32]) -> Option<Self> {
        let count = anchors.len();
        let fits = (1..=MAX_ANCHORS).contains(&count)
            && target > 0.0
            && peak > 0.0
            && knee[0] < 1.0
            && [target, peak]
                .iter()
                .chain(&knee)
                .chain(anchors)
                .all(|n| n.is_finite());
        fits.then(|| {
            let mut points = [0.0; MAX_ANCHORS];
            for (point, anchor) in points.iter_mut().zip(anchors) {
                *point = anchor.clamp(0.0, 1.0);
            }
            let knee = if knee[0] >= MIN_KNEE {
                knee.map(|k| k.clamp(0.0, 1.0))
            } else {
                [0.0; 2]
            };
            Self {
                target: target.min(peak),
                peak,
                knee,
                anchors: points,
                count,
            }
        })
    }

    /// Reads the curve for the whole picture from the HDR10+ metadata of
    /// `frame`.
    ///
    /// The scene peak comes from [`hdr10_plus_peak`]. Returns `None` if the
    /// frame has no HDR10+ curve, or if its values are not valid for
    /// [`new`](Self::new).
    #[cfg(feature = "frames")]
    pub fn of(frame: &frame::Video) -> Option<Self> {
        let hdr_plus = ffmpeg_safe::frame::<sys::DynamicHdrPlus>(frame)?;
        let params = &hdr_plus.params[0];
        if hdr_plus.num_windows == 0 || params.tone_mapping_flag != 1 {
            return None;
        }
        let count = usize::from(params.num_bezier_curve_anchors).min(MAX_ANCHORS);
        let anchors: Vec<f32> = params.bezier_curve_anchors[..count]
            .iter()
            .map(|&anchor| ratio(anchor))
            .collect();
        Self::new(
            ratio(hdr_plus.targeted_system_display_maximum_luminance),
            hdr10_plus_peak(frame)?,
            [ratio(params.knee_point_x), ratio(params.knee_point_y)],
            &anchors,
        )
    }

    /// Returns the control points between the ends of the Bézier curve.
    pub fn anchors(&self) -> &[f32] {
        &self.anchors[..self.count]
    }

    /// Fits the curve to a screen with a peak of `display` nits.
    ///
    /// Returns `None` if the peak of the scene is not above that of the
    /// screen. The scene then needs no change.
    pub fn fitted(&self, display: f32) -> Option<Fitted> {
        if self.peak <= display {
            return None;
        }
        let degree = self.count + 1;
        let (target, n) = (self.target, degree as f32);
        let mut points = [0.0; MAX_ANCHORS + 2];
        points[1..degree].copy_from_slice(self.anchors());
        points[degree] = 1.0;
        let [mut knee_x, mut knee_y] = self.knee;
        if display < target {
            // A dimmer screen: the knee lowered for more room above it, and
            // the curve nearer a clip, the dimmer the more.
            let u = display / target;
            knee_x *= u;
            knee_y *= u;
            let beta = n * knee_x / (1.0 - knee_x);
            let clip = (knee_x * self.peak / display).min(beta / (beta + 1.0));
            knee_y = mix(clip, knee_y, u);
            for point in &mut points[2..=degree] {
                *point = mix(1.0, *point, u);
            }
            points[1] = mix(intercept(degree, knee_x, knee_y), points[1], u);
        } else if display > target {
            // A brighter screen: the curve nearer a straight line, the
            // nearer the scene's peak the more.
            let w = (1.0 - (display - target) / (self.peak - target)).powf(1.4);
            knee_y *= target / display;
            knee_y = mix(knee_x * display / self.peak, knee_y, w);
            for (p, point) in points.iter_mut().enumerate().take(degree).skip(2) {
                *point = mix(p as f32 / n, *point, w);
            }
            points[1] = mix(intercept(degree, knee_x, knee_y), points[1], w);
        }
        Some(Fitted {
            knee: [knee_x, knee_y],
            degree,
            points,
        })
    }

    /// Returns the parameters for the shaders, fitted to a screen with a peak
    /// of `display` nits.
    ///
    /// If the scene fits on the screen without a change, all values are 0.
    /// Otherwise, the values are in this order, and the rest are 0:
    ///
    /// - The degree of the Bézier curve.
    /// - The peak of the scene relative to SDR white.
    /// - The two values of the knee.
    /// - The control points after black. The last one is 1.
    pub fn params(&self, display: f32) -> [f32; SCENE_PARAMS] {
        let mut params = [0.0; SCENE_PARAMS];
        let Some(fitted) = self.fitted(display) else {
            return params;
        };
        let degree = fitted.degree;
        params[0] = degree as f32;
        params[1] = self.peak / REFERENCE_WHITE_NITS;
        params[2..4].copy_from_slice(&fitted.knee);
        params[4..4 + degree].copy_from_slice(&fitted.points[1..=degree]);
        params
    }

    /// Writes the curve to `frame` as HDR10+ metadata for the whole picture.
    ///
    /// Use it for a picture that was read back from the GPU, so that
    /// [`of`](Self::of) can read the curve again. The peak of the scene
    /// becomes the maximum of red, green and blue. Returns `false` if FFmpeg
    /// cannot allocate the metadata.
    #[must_use]
    #[cfg(feature = "frames")]
    pub fn attach(&self, frame: &mut frame::Video) -> bool {
        let rational = |n: f32, den: i32| ffi::AVRational {
            num: (n * den as f32).round() as i32,
            den,
        };
        let Some(hdr_plus) = ffmpeg_safe::add_hdr_plus(frame) else {
            return false;
        };
        hdr_plus.itu_t_t35_country_code = 0xB5;
        hdr_plus.application_version = 1;
        hdr_plus.num_windows = 1;
        hdr_plus.targeted_system_display_maximum_luminance = rational(self.target, 1);
        let params = &mut hdr_plus.params[0];
        // As FFmpeg parses them: parts of 100,000 of 10,000 nits.
        params.maxscl = [rational(self.peak / crate::PQ_PEAK_NITS, 100_000); 3];
        params.tone_mapping_flag = 1;
        params.knee_point_x = rational(self.knee[0], 4095);
        params.knee_point_y = rational(self.knee[1], 4095);
        params.num_bezier_curve_anchors = self.count as u8;
        for (into, &anchor) in params.bezier_curve_anchors.iter_mut().zip(self.anchors()) {
            *into = rational(anchor, 1023);
        }
        true
    }
}

/// The HDR10+ curve of a scene, fitted to a screen.
///
/// It maps a share of the scene peak to a share of the screen peak.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fitted {
    /// The point where the straight line ends and the Bézier curve starts, as
    /// shares of the scene peak and the screen peak.
    pub knee: [f32; 2],
    /// The degree of the Bézier curve.
    pub degree: usize,
    /// The control points of the Bézier curve, `points[..=degree]`.
    ///
    /// The first is 0 and the last is 1.
    pub points: [f32; MAX_ANCHORS + 2],
}

impl Fitted {
    /// Returns the light on the screen for the light `x` of the scene.
    ///
    /// `x` is a share of the scene peak, and the result is a share of the
    /// screen peak. Values of `x` outside 0 to 1 are limited to that range.
    pub fn at(&self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        let [knee_x, knee_y] = self.knee;
        if x <= knee_x && knee_x > 0.0 {
            return x * knee_y / knee_x;
        }
        let t = (x - knee_x) / (1.0 - knee_x);
        knee_y + (1.0 - knee_y) * bezier(&self.points[..=self.degree], t)
    }

    /// As much as its table under `headroom` can be off it, as the table is
    /// straight between its steps: an eighth of a step's square times the
    /// curve's sharpest bend, which is `degree (degree − 1)` times its
    /// points' largest second difference at most, scaled from the knee up.
    #[cfg(test)]
    pub(crate) fn table_off_by(&self, headroom: f32) -> f32 {
        let n = self.degree as f32;
        let bend = self.points[..=self.degree]
            .windows(3)
            .map(|p| (p[2] - 2.0 * p[1] + p[0]).abs())
            .fold(0.0, f32::max);
        let step = 1.0 / TABLE_STEPS as f32;
        step * step / 8.0 * n * (n - 1.0) * bend * (1.0 - self.knee[1]) * headroom
    }
}

/// A scene's curve fitted under a screen's headroom, for the CPU: the
/// straight line to the knee worked out, the Bézier curve from it looked up
/// in a table rather than worked out for each pixel.
#[cfg(feature = "frames")]
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct CurveTable {
    /// Light relative to SDR white to a part of the scene's peak.
    per_light: f32,
    /// The knee's part of the scene's peak, and the straight line's slope
    /// to it, from a part of the scene's peak to light relative to SDR
    /// white.
    knee: f32,
    slope: f32,
    /// Steps of the Bézier curve per part of the scene's peak past the knee.
    per_past: f32,
    /// The Bézier curve at each step, relative to SDR white.
    steps: Box<[f32]>,
}

#[cfg(feature = "frames")]
impl CurveTable {
    /// `curve` fitted under `headroom` over SDR white, unless the scene fits
    /// under it as it is.
    pub(crate) fn new(curve: &SceneCurve, headroom: f32) -> Option<Self> {
        let fitted = curve.fitted(headroom * REFERENCE_WHITE_NITS)?;
        let [knee_x, knee_y] = fitted.knee;
        let points = &fitted.points[..=fitted.degree];
        let steps = (0..=TABLE_STEPS)
            .map(|step| {
                let t = step as f32 / TABLE_STEPS as f32;
                (knee_y + (1.0 - knee_y) * bezier(points, t)) * headroom
            })
            .collect();
        Some(Self {
            per_light: REFERENCE_WHITE_NITS / curve.peak,
            knee: knee_x,
            slope: if knee_x > 0.0 {
                knee_y / knee_x * headroom
            } else {
                0.0
            },
            per_past: TABLE_STEPS as f32 / (1.0 - knee_x),
            steps,
        })
    }

    /// Light relative to SDR white, fitted.
    #[inline(always)]
    pub(crate) fn tone(&self, light: f32) -> f32 {
        let x = light * self.per_light;
        if x <= self.knee {
            return x * self.slope;
        }
        let at = ((x - self.knee) * self.per_past).min(TABLE_STEPS as f32);
        let step = (at as usize).min(TABLE_STEPS - 1);
        let past = at - step as f32;
        self.steps[step] + (self.steps[step + 1] - self.steps[step]) * past
    }
}

/// Where the curve meets its first control point, for a slope at the knee
/// like the straight line's below it: where Annex B pulls that point as a
/// screen's peak nears black or the scene's.
fn intercept(degree: usize, knee_x: f32, knee_y: f32) -> f32 {
    let n = degree as f32;
    if knee_x <= 0.0 || knee_y >= 1.0 {
        return 1.0 / n;
    }
    let slope = knee_y / knee_x * (1.0 - knee_x) / (1.0 - knee_y);
    (slope / n).min(1.0)
}

/// The Bézier curve through `points` at `t` in 0..=1, in Bernstein's form,
/// each term from the one before, from whichever end `t` is nearer, so the
/// first term, the far end's weight to the curve's degree, is never under
/// a half's.
pub(crate) fn bezier(points: &[f32], t: f32) -> f32 {
    let degree = points.len() - 1;
    let from_end = t > 0.5;
    let near = if from_end { 1.0 - t } else { t };
    let ratio = near / (1.0 - near);
    let mut term = (1.0 - near).powi(degree as i32);
    let mut sum = 0.0;
    for p in 0..=degree {
        let point = if from_end {
            points[degree - p]
        } else {
            points[p]
        };
        sum += term * point;
        term *= (degree - p) as f32 / (p + 1) as f32 * ratio;
    }
    sum
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(feature = "frames")]
fn ratio(n: ffi::AVRational) -> f32 {
    if n.den == 0 {
        0.0
    } else {
        n.num as f32 / n.den as f32
    }
}

#[cfg(test)]
#[path = "tests/curve.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/curve_properties.rs"]
mod properties;
