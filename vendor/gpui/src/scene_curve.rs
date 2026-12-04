//! Plays: HDR10+'s tone mapping curve for a scene (SMPTE ST 2094-40), as
//! Plays reads it from a video's frames, fitted to the screen it's drawn on
//! as the standard's Annex B says, for the HDR shaders to follow rather
//! than their own curve (see PLAYS.md). Plays' `crates/hdr` fits it the
//! same way on the CPU, which Plays' tests check against this.

/// HDR reference white (BT.2408), shown as SDR white.
const REFERENCE_WHITE_NITS: f32 = 203.;

/// The most control points a curve has between its ends.
const MOST_ANCHORS: usize = 15;

/// Floats in a curve's bytes, and in its shader parameters.
pub const SCENE_CURVE_FLOATS: usize = 20;

/// HDR10+'s curve for a scene, made for a display of `target_nits`: a
/// straight line from black to its knee, then a Bézier curve to the
/// scene's peak, which lands on the display's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SceneCurve {
    /// The peak of the display it was made for, in nits; no more than
    /// `peak_nits`.
    pub target_nits: f32,
    /// The scene's peak, in nits, where the curve ends.
    pub peak_nits: f32,
    /// Where the straight line ends and the Bézier curve begins: a part of
    /// the scene's peak (under 1), and of the display's.
    pub knee: [f32; 2],
    /// The Bézier curve's control points between its ends, each a part of
    /// the display's peak: `anchor_count` of them, the rest 0.
    pub anchors: [f32; MOST_ANCHORS],
    /// How many `anchors` it has: 1 to 15.
    pub anchor_count: usize,
}

impl SceneCurve {
    /// As a pixel buffer's `PlaysSceneCurve` attachment holds it: its
    /// target, peak, knee, anchor count and anchors, as native-endian
    /// `f32`s.
    pub fn to_bytes(&self) -> [u8; SCENE_CURVE_FLOATS * 4] {
        let mut floats = [0.; SCENE_CURVE_FLOATS];
        floats[..5].copy_from_slice(&[
            self.target_nits,
            self.peak_nits,
            self.knee[0],
            self.knee[1],
            self.anchor_count as f32,
        ]);
        floats[5..].copy_from_slice(&self.anchors);
        let mut bytes = [0; SCENE_CURVE_FLOATS * 4];
        for (bytes, float) in bytes.chunks_exact_mut(4).zip(floats) {
            bytes.copy_from_slice(&float.to_ne_bytes());
        }
        bytes
    }

    /// As `to_bytes` made it, if it's a curve's.
    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        if bytes.len() != SCENE_CURVE_FLOATS * 4 {
            return None;
        }
        let mut floats = [0.; SCENE_CURVE_FLOATS];
        for (float, bytes) in floats.iter_mut().zip(bytes.chunks_exact(4)) {
            *float = f32::from_ne_bytes(bytes.try_into().ok()?);
        }
        let count = floats[4];
        let fits = (1. ..=MOST_ANCHORS as f32).contains(&count)
            && floats[1] > 0.
            && (0. ..1.).contains(&floats[2])
            && floats.iter().all(|float| float.is_finite());
        fits.then(|| Self {
            target_nits: floats[0],
            peak_nits: floats[1],
            knee: [floats[2], floats[3]],
            anchors: floats[5..].try_into().unwrap(),
            anchor_count: count as usize,
        })
    }

    /// For the shaders, fitted to a screen whose peak is `display_nits`:
    /// the Bézier curve's degree, which is 0 where the scene fits under the
    /// screen's peak as it is and the shaders tone map it their own way;
    /// the scene's peak relative to SDR white; the knee; then the control
    /// points after black, the last 1.
    pub fn shader_params(&self, display_nits: f32) -> [f32; SCENE_CURVE_FLOATS] {
        let mut params = [0.; SCENE_CURVE_FLOATS];
        let count = self.anchor_count.min(MOST_ANCHORS);
        if self.peak_nits <= display_nits || count == 0 {
            return params;
        }
        let degree = count + 1;
        let (target, peak, n) = (self.target_nits, self.peak_nits, degree as f32);
        // The control points after black: the anchors, then 1.
        let mut points = [0.; MOST_ANCHORS + 1];
        points[..count].copy_from_slice(&self.anchors[..count]);
        points[count] = 1.;
        let [mut knee_x, mut knee_y] = self.knee;
        if display_nits < target {
            // A dimmer screen: the knee lowered for more room above it, and
            // the curve nearer a clip, the dimmer the more.
            let u = display_nits / target;
            knee_x *= u;
            knee_y *= u;
            let beta = n * knee_x / (1. - knee_x);
            let clip = (knee_x * peak / display_nits).min(beta / (beta + 1.));
            knee_y = mix(clip, knee_y, u);
            for point in &mut points[1..degree] {
                *point = mix(1., *point, u);
            }
            points[0] = mix(intercept(degree, knee_x, knee_y), points[0], u);
        } else if display_nits > target {
            // A brighter screen: the curve nearer a straight line, the
            // nearer the scene's peak the more.
            let w = (1. - (display_nits - target) / (peak - target)).powf(1.4);
            knee_y *= target / display_nits;
            knee_y = mix(knee_x * display_nits / peak, knee_y, w);
            for (i, point) in points.iter_mut().enumerate().take(degree - 1).skip(1) {
                *point = mix((i + 1) as f32 / n, *point, w);
            }
            points[0] = mix(intercept(degree, knee_x, knee_y), points[0], w);
        }
        params[..4].copy_from_slice(&[degree as f32, peak / REFERENCE_WHITE_NITS, knee_x, knee_y]);
        params[4..].copy_from_slice(&points);
        params
    }
}

/// Where the curve meets its first control point, for a slope at the knee
/// like the straight line's below it.
fn intercept(degree: usize, knee_x: f32, knee_y: f32) -> f32 {
    let n = degree as f32;
    if knee_x <= 0. || knee_y >= 1. {
        return 1. / n;
    }
    let slope = knee_y / knee_x * (1. - knee_x) / (1. - knee_y);
    (slope / n).min(1.)
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
