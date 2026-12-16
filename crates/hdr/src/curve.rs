//! HDR10+'s own tone mapping for a scene (SMPTE ST 2094-40): a curve from
//! the scene's light, up to its peak, to a display's, made for a display of
//! a given peak, a straight line from black to a knee and a Bézier curve
//! from there. Fitted to a screen of another peak as the standard's Annex B
//! says, as libplacebo fits it. vendor/gpui fits it under the headroom it
//! draws with, for the shaders' prelude to follow (`SceneCurve::params`).

#[cfg(feature = "frames")]
use ffmpeg_next::{ffi, frame};
#[cfg(feature = "frames")]
use ffmpeg_safe::sys;

use crate::REFERENCE_WHITE_NITS;
#[cfg(feature = "frames")]
use crate::hdr10_plus_peak;

/// The most control points a curve has between its ends.
pub const MOST_ANCHORS: usize = 15;

/// Under half of HDR10+'s least step, a knee is at black.
const LEAST_KNEE: f32 = 0.5 / 4095.0;

/// Steps in a curve's table, over the scene's light up to its peak.
#[cfg(feature = "frames")]
const TABLE_STEPS: usize = 4096;

/// Floats a scene's curve takes in the shaders (`SceneCurve::params`).
pub const SCENE_PARAMS: usize = 20;

/// HDR10+'s curve for a scene, as its metadata gives it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneCurve {
    /// The peak of the display it was made for, in nits; never over the
    /// scene's.
    pub target: f32,
    /// The scene's peak, in nits, where the curve ends.
    pub peak: f32,
    /// Where the straight line ends and the Bézier curve begins: a part of
    /// the scene's peak (under 1), and of the display's.
    pub knee: [f32; 2],
    /// The Bézier curve's control points between its ends, each a part of
    /// the display's peak: `count` of them, the rest 0.
    pub anchors: [f32; MOST_ANCHORS],
    pub count: usize,
}

impl SceneCurve {
    /// A curve made for a display of `target` nits, for a scene whose peak
    /// is `peak` nits, unless it makes no curve: no anchors or more than
    /// there can be, a knee at the scene's peak, or peaks that are none.
    /// The rest is clamped into its range, and a knee at black, or nearer
    /// it than HDR10+ can say, is black, so black stays black.
    pub fn new(target: f32, peak: f32, knee: [f32; 2], anchors: &[f32]) -> Option<Self> {
        let count = anchors.len();
        let fits = (1..=MOST_ANCHORS).contains(&count)
            && target > 0.0
            && peak > 0.0
            && knee[0] < 1.0
            && [target, peak]
                .iter()
                .chain(&knee)
                .chain(anchors)
                .all(|n| n.is_finite());
        fits.then(|| {
            let mut points = [0.0; MOST_ANCHORS];
            for (point, anchor) in points.iter_mut().zip(anchors) {
                *point = anchor.clamp(0.0, 1.0);
            }
            let knee = if knee[0] >= LEAST_KNEE {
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

    /// `frame`'s, as its HDR10+ gives it for the whole picture, if it gives
    /// one: the scene's peak as `hdr10_plus_peak`.
    #[cfg(feature = "frames")]
    pub fn of(frame: &frame::Video) -> Option<Self> {
        let hdr_plus = ffmpeg_safe::frame::<sys::DynamicHdrPlus>(frame)?;
        let params = &hdr_plus.params[0];
        if hdr_plus.num_windows == 0 || params.tone_mapping_flag != 1 {
            return None;
        }
        let count = usize::from(params.num_bezier_curve_anchors).min(MOST_ANCHORS);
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

    /// Its control points between its ends.
    pub fn anchors(&self) -> &[f32] {
        &self.anchors[..self.count]
    }

    /// Fitted to a screen whose peak is `display` nits, unless the scene
    /// fits under it as it is: then it's shown as it is.
    pub fn fitted(&self, display: f32) -> Option<Fitted> {
        if self.peak <= display {
            return None;
        }
        let degree = self.count + 1;
        let (target, n) = (self.target, degree as f32);
        let mut points = [0.0; MOST_ANCHORS + 2];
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

    /// For the shaders, fitted to a screen whose peak is `display` nits:
    /// the curve's degree, 0 where the scene fits under the screen as it
    /// is; the scene's peak relative to SDR white; the knee; then the
    /// control points after black, the last 1.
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

    /// Put it on `frame` as HDR10+ for the whole picture, the scene's peak
    /// as its brightest red, green and blue: for a picture read back from
    /// the GPU, for `of` to find again. False if FFmpeg had no memory for
    /// it.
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

/// A scene's curve fitted to a screen: from a part of the scene's peak to
/// a part of the screen's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fitted {
    pub knee: [f32; 2],
    /// The Bézier curve's: its control points are `points[..=degree]`, the
    /// first 0 and the last 1.
    pub degree: usize,
    pub points: [f32; MOST_ANCHORS + 2],
}

impl Fitted {
    /// Light `x`, a part of the scene's peak, as a part of the screen's.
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
