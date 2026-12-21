// HDR's light and its curves, for WGSL's shaders: the math of the hdr
// crate, which its tests check this against on the GPU. After the
// constants, which the crate's build script writes.

// --- PQ and HLG --- //

// e^x − 1 for x in −0.21..=0, which WGSL has no function for: its series
// to x⁶, within 1.5e-8 of it there.
fn expm1_near_zero(x: vec3<f32>) -> vec3<f32> {
    return x * (1.0 + x / 2.0 * (1.0 + x / 3.0 * (1.0 + x / 4.0 * (1.0 + x / 5.0 * (1.0 + x / 6.0)))));
}

// PQ's EOTF, for each of three signals, none taken over 1, as the hdr
// crate's: 1 − the signal's m2th root worked out apart, as taking c1 and c3
// times it from numbers near them leaves f32 a few bits of a bright
// signal's light. No signal below c1^m2 (7.3e-7) has any.
fn pq_to_nits(signal: vec3<f32>) -> vec3<f32> {
    let q = -expm1_near_zero(log(max(signal, vec3<f32>(1e-7))) / PQ_M2);
    return PQ_PEAK_NITS * pow(max((1.0 - PQ_C1) - q, vec3<f32>(0.0)) / ((PQ_C2 - PQ_C3) + PQ_C3 * q), vec3<f32>(1.0 / PQ_M1));
}

// PQ's inverse EOTF: nits to a signal in 0..=1.
fn nits_to_pq(nits: f32) -> f32 {
    let y = pow(saturate(nits / PQ_PEAK_NITS), PQ_M1);
    return pow((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y), PQ_M2);
}

// HLG's OETF: scene light in 0..=1 to a signal in 0..=1.
fn scene_to_hlg(light: f32) -> f32 {
    let e = saturate(light);
    if (e <= 1.0 / 12.0) {
        return sqrt(3.0 * e);
    }
    return HLG_A * log(12.0 * e - HLG_B) + HLG_C;
}

// HLG signals, none taken over 1, to nits on its nominal display.
fn hlg_to_nits(signal: vec3<f32>) -> vec3<f32> {
    let scene = select((exp((signal - HLG_C) / HLG_A) + HLG_B) / 12.0, signal * signal / 3.0, signal <= vec3<f32>(0.5));
    let luma = dot(scene, BT2020_LUMA);
    return HLG_PEAK_NITS * pow(max(luma, 0.0), HLG_GAMMA - 1.0) * scene;
}

// --- Fitted under a screen's headroom --- //

// Float `i` of thirty-two parameters.
fn param32(params: array<vec4<f32>, 8>, i: i32) -> f32 {
    var values = params;
    return values[i / 4][i % 4];
}

// Float `i` of twenty parameters.
fn param20(params: array<vec4<f32>, 5>, i: i32) -> f32 {
    var values = params;
    return values[i / 4][i % 4];
}

// Reinhard's: unchanged up to the knee, `share` of the headroom, then
// rolled off: reaching the headroom at the video's peak (relative to SDR
// white) if that's known (above 0), easing toward it if not.
fn reinhard(x: f32, share: f32, headroom: f32, peak: f32) -> f32 {
    let knee = share * headroom;
    if (x <= knee) {
        return x;
    }
    let room = headroom - knee;
    let past = (x - knee) / room;
    if (peak > 0.0) {
        let white = max((peak - knee) / room, 1.0);
        return knee + room * min(past * (1.0 + past / (white * white)) / (1.0 + past), 1.0);
    }
    return knee + room * (1.0 - exp(-past));
}

// The brightest channel follows Reinhard's curve and the others scale with
// it, which keeps the hue.
fn tone_map(rgb: vec3<f32>, share: f32, headroom: f32, peak: f32) -> vec3<f32> {
    let brightest = max(rgb.r, max(rgb.g, rgb.b));
    if (brightest <= 0.0) {
        return rgb;
    }
    return rgb * (reinhard(brightest, share, headroom, peak) / brightest);
}

// Light relative to SDR white by HDR10+'s curve for the scene, as a part of
// the headroom: a straight line to the knee, then the Bézier curve in
// Bernstein's form, each term from the one before, from whichever end it's
// nearer. `curve` is as the hdr crate's SceneCurve::params.
fn scene_curve(light: f32, curve: array<vec4<f32>, 5>) -> f32 {
    let x = saturate(light / param20(curve, 1));
    let knee_x = param20(curve, 2);
    let knee_y = param20(curve, 3);
    if (x <= knee_x && knee_x > 0.0) {
        return x * knee_y / knee_x;
    }
    let t = (x - knee_x) / (1.0 - knee_x);
    let degree = i32(param20(curve, 0));
    let from_end = t > 0.5;
    let near = select(t, 1.0 - t, from_end);
    let ratio = near / (1.0 - near);
    var term = pow(1.0 - near, f32(degree));
    var sum = 0.0;
    for (var p = 0; p <= degree; p++) {
        let i = select(p, degree - p, from_end);
        // Control point i: black, then the curve's floats from the fifth.
        var point = 0.0;
        if (i > 0) {
            point = param20(curve, 3 + i);
        }
        sum += term * point;
        term *= f32(degree - p) / f32(p + 1) * ratio;
    }
    return knee_y + (1.0 - knee_y) * sum;
}

// As tone_map, by HDR10+'s curve for the scene.
fn scene_tone_map(rgb: vec3<f32>, headroom: f32, curve: array<vec4<f32>, 5>) -> vec3<f32> {
    let brightest = max(rgb.r, max(rgb.g, rgb.b));
    if (brightest <= 0.0) {
        return rgb;
    }
    return rgb * (scene_curve(brightest, curve) * headroom / brightest);
}

// A PQ signal through Dolby Vision's curve for the shot, before the
// screen's black and peak, as the hdr crate's ShotShape: CM v4's where
// `shot` says (its first float 2), Hermite's cubic between its anchors and
// lines past them; else ST 2094-10's, signals outside the shot's darkest
// and brightest taken as them.
fn shot_curve_at(x: f32, shot: array<vec4<f32>, 8>) -> f32 {
    if (param32(shot, 0) == 2.0) {
        let x1 = param32(shot, 1);
        let x2 = param32(shot, 15);
        let x3 = param32(shot, 2);
        if (x <= x1) {
            return param32(shot, 3) + (x - x1) * param32(shot, 16);
        }
        if (x >= x3) {
            return param32(shot, 5) + (x - x3) * param32(shot, 18);
        }
        let below = x < x2;
        let xa = select(x2, x1, below);
        let run = select(x3, x2, below) - xa;
        let ya = select(param32(shot, 4), param32(shot, 3), below);
        let yb = select(param32(shot, 5), param32(shot, 4), below);
        let sa = select(param32(shot, 17), param32(shot, 16), below);
        let sb = select(param32(shot, 18), param32(shot, 17), below);
        let t = (x - xa) / run;
        let t2 = t * t;
        let t3 = t2 * t;
        return (2.0 * t3 - 3.0 * t2 + 1.0) * ya + (t3 - 2.0 * t2 + t) * run * sa + (-2.0 * t3 + 3.0 * t2) * yb + (t3 - t2) * run * sb;
    }
    let low = param32(shot, 1);
    let u = clamp(x, low, param32(shot, 2)) - low;
    return (param32(shot, 3) + param32(shot, 4) * u) / (1.0 + param32(shot, 5) * u);
}

// `fitted`, BT.709 light relative to the screen's SDR white, its colors'
// saturation changed by a shot's trims, as the hdr crate's `saturated`
// (SMPTE ST 2094-10's equation 9). `shot` is as ShotFit::params.
fn shot_saturated(fitted: vec3<f32>, shot: array<vec4<f32>, 8>) -> vec3<f32> {
    let gain = param32(shot, 12);
    if (gain == 0.0) {
        return fitted;
    }
    let luminance = dot(fitted, BT709_LUMA);
    if (luminance <= 0.0) {
        return fitted;
    }
    let ratio = (1.0 + param32(shot, 11)) * fitted / luminance;
    let saturated = min(fitted * pow(max(ratio, vec3<f32>(1e-30)), vec3<f32>(gain)), vec3<f32>(param32(shot, 13)));
    return select(fitted, saturated, ratio > vec3<f32>(0.0));
}

// An angle in radians, a whole number of turns added to it, in 0..2π.
fn in_one_turn(angle: f32) -> f32 {
    let turn = 6.2831855;
    return angle - turn * floor(angle / turn);
}

// `rgb`, BT.709 light relative to the screen's SDR white, its chroma in
// ICtCp (BT.2100) scaled and turned by a shot's six-vector trims, each
// mixed between those for the two of BT.709's primaries and secondaries
// either side of its hue, as the hdr crate's `six_vectored` and
// `vector_at`. `shot` is as ShotFit::params.
fn shot_six_vectored(rgb: vec3<f32>, shot: array<vec4<f32>, 8>) -> vec3<f32> {
    var none = true;
    for (var i = 20; i < 32; i++) {
        none = none && param32(shot, i) == 0.0;
    }
    if (none) {
        return rgb;
    }
    let white = param32(shot, 14);
    let lms = BT709_TO_LMS * (rgb * white);
    let ictcp = LMS_TO_ICTCP * vec3<f32>(nits_to_pq(lms.x), nits_to_pq(lms.y), nits_to_pq(lms.z));
    let hue = atan2(ictcp.z, ictcp.y);
    var hues = SIX_VECTOR_HUES;
    var first = 0;
    var past = 7.0;
    for (var k = 0; k < 6; k++) {
        let round_from = in_one_turn(hue - hues[k]);
        if (round_from < past) {
            first = k;
            past = round_from;
        }
    }
    let next = (first + 1) % 6;
    let t = min(past / in_one_turn(hues[next] - hues[first]), 1.0);
    let here = vec2<f32>(param32(shot, 20 + first), param32(shot, 26 + first));
    let there = vec2<f32>(param32(shot, 20 + next), param32(shot, 26 + next));
    let mixed = here + (there - here) * t;
    let scale = 1.0 + mixed.x;
    let sine = mixed.y;
    let cosine = 1.0 - sine * sine / 2.0;
    let turned = vec3<f32>(ictcp.x, scale * (ictcp.y * cosine - ictcp.z * sine), scale * (ictcp.y * sine + ictcp.z * cosine));
    let nits = pq_to_nits(saturate(ICTCP_TO_LMS * turned));
    return min(LMS_TO_BT709 * nits / white, vec3<f32>(param32(shot, 13)));
}

// A PQ signal of a pixel's brightest channel through a shot's curve, then
// its trims between the screen's black and peak, as the hdr crate's
// ShotFit::signal: a PQ signal of the screen's.
fn shot_fitted_signal(x: f32, shot: array<vec4<f32>, 8>) -> f32 {
    let black = param32(shot, 6);
    let peak = param32(shot, 7);
    let range = peak - black;
    let y = clamp(shot_curve_at(x, shot), black, peak);
    let trimmed = pow(saturate(param32(shot, 8) * (y - black) / range + param32(shot, 9)), param32(shot, 10));
    return black + trimmed * range;
}

// --- Tone detail --- //

// What a shot's fitting flattens, added back as far as its tone detail
// factor says (US 9,961,237, equations 11 to 14; SMPTE ST 2094-10's Annex
// B.3), as the hdr crate's Detail: how far each pixel's brightest channel
// is fitted down, in PQ, blurred over the picture at its video's size; a
// pixel then gets its own, less the blur, as far as the edge mask keeps
// it. A renderer blurs the differences (`shot_detail_difference`) by
// `shot_detail_blurred`, across then down, and hands `shot_tone_map` what
// `shot_detail` gives for each pixel.

// How far a shot's curve and trims take the brightest channel of `rgb`,
// BT.709 light relative to SDR white, down, in PQ. `shot` is as
// ShotFit::params.
fn shot_detail_difference(rgb: vec3<f32>, shot: array<vec4<f32>, 8>) -> f32 {
    let brightest = max(rgb.r, max(rgb.g, rgb.b));
    if (brightest <= 0.0) {
        return 0.0;
    }
    let x = nits_to_pq(brightest * REFERENCE_WHITE_NITS);
    return x - shot_fitted_signal(x, shot);
}

// A pixel's blurred difference, `blurred`, and the share of tone detail it
// keeps by the edge mask, from the blur at the pixels to its left, right,
// top and bottom (`around`): none where the blur's slopes, central
// differences, weighed by DETAIL_EDGES, reach 1.
fn shot_detail(blurred: f32, around: vec4<f32>) -> vec2<f32> {
    let slopes = (abs(around.y - around.x) + abs(around.w - around.z)) / 2.0;
    return vec2<f32>(blurred, 1.0 - saturate(slopes * DETAIL_EDGES));
}

// `shot_detail` for `position`, a point of the video as parts of its size,
// from `blurred`, its differences blurred at the video's size, read by
// `linear`, a linear sampler that clamps to its edges.
fn shot_detail_at(blurred: texture_2d<f32>, linear: sampler, position: vec2<f32>) -> vec2<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(blurred));
    let around = vec4<f32>(
        textureSampleLevel(blurred, linear, position - vec2<f32>(texel.x, 0.0), 0.0).r,
        textureSampleLevel(blurred, linear, position + vec2<f32>(texel.x, 0.0), 0.0).r,
        textureSampleLevel(blurred, linear, position - vec2<f32>(0.0, texel.y), 0.0).r,
        textureSampleLevel(blurred, linear, position + vec2<f32>(0.0, texel.y), 0.0).r,
    );
    return shot_detail(textureSampleLevel(blurred, linear, position, 0.0).r, around);
}

// `position`, a point of a video as parts of its size, held at the middle
// of the nearest texel of `picture`, the part of its frames the picture
// fills (as ShotFit::picture), for a video `size` texels big: where the
// differences tone detail blurs are read, so bars take those of the
// picture's edge and the blur holds there, as the hdr crate's Detail.
fn shot_detail_held(position: vec2<f32>, picture: vec4<f32>, size: vec2<f32>) -> vec2<f32> {
    let first = min(floor(picture.xy * size + 0.5), size - 1.0);
    let last = max(floor(picture.zw * size + 0.5) - 1.0, first);
    return clamp(position, (first + 0.5) / size, (last + 0.5) / size);
}

// Tone detail's blur at the texel `at` of `differences`, a pass a way:
// across its row by DETAIL_ACROSS, or down its column by DETAIL_DOWN where
// `down`, its edges held.
fn shot_detail_blurred(differences: texture_2d<f32>, at: vec2<i32>, down: bool) -> f32 {
    let size = vec2<i32>(textureDimensions(differences));
    let step = select(vec2<i32>(1, 0), vec2<i32>(0, 1), down);
    let taps = select(5, 2, down);
    var sum = textureLoad(differences, at, 0).r * select(DETAIL_ACROSS[0], DETAIL_DOWN[0], down);
    for (var k = 1; k <= taps; k++) {
        let weight = select(DETAIL_ACROSS[k], DETAIL_DOWN[min(k, 2)], down);
        let before = clamp(at - step * k, vec2<i32>(0), size - 1);
        let after = clamp(at + step * k, vec2<i32>(0), size - 1);
        sum += weight * (textureLoad(differences, before, 0).r + textureLoad(differences, after, 0).r);
    }
    return sum;
}

// Light relative to SDR white by Dolby Vision's curve for the shot and its
// trims, as the hdr crate's ShotFit: the brightest channel's PQ signal
// through the curve, then the trims between the screen's black and peak,
// then tone detail, by `detail` as `shot_detail` gives it (none for 0),
// the others scaled with it; then the colors' saturation, then the
// six-vector trims. Relative to the screen's SDR white, which Dolby grades
// at 100 nits, so up to the headroom. `shot` is as ShotFit::params.
fn shot_tone_map(rgb: vec3<f32>, shot: array<vec4<f32>, 8>, detail: vec2<f32>) -> vec3<f32> {
    let brightest = max(rgb.r, max(rgb.g, rgb.b));
    if (brightest <= 0.0) {
        return rgb;
    }
    let x = nits_to_pq(brightest * REFERENCE_WHITE_NITS);
    let fitted_signal = shot_fitted_signal(x, shot);
    let kept = param32(shot, 19) * detail.y;
    var signal = fitted_signal;
    if (kept > 0.0) {
        signal = clamp(fitted_signal + kept * (x - fitted_signal - detail.x), param32(shot, 6), param32(shot, 7));
    }
    let nits = pq_to_nits(vec3<f32>(signal)).x;
    let fitted = rgb * (nits / param32(shot, 14) / brightest);
    return shot_six_vectored(shot_saturated(fitted, shot), shot);
}

// Light relative to SDR white by BT.2390's EETF, as the hdr crate's Bt2390:
// the brightest channel's PQ signal, relative to the video's peak's, left
// alone up to the knee, then Hermite's spline to the screen's peak, black
// raised to the screen's; the others scaled with it. `curve` is as
// ToneCurve::params.
fn bt2390_tone_map(rgb: vec3<f32>, curve: array<vec4<f32>, 8>) -> vec3<f32> {
    let brightest = max(rgb.r, max(rgb.g, rgb.b));
    if (brightest <= 0.0) {
        return rgb;
    }
    let peak = param32(curve, 1);
    let black = param32(curve, 2);
    let top = param32(curve, 3);
    let knee = param32(curve, 4);
    let e1 = nits_to_pq(brightest * REFERENCE_WHITE_NITS) / peak;
    var e2 = top;
    if (e1 < knee) {
        e2 = e1;
    } else if (e1 < 1.0) {
        let t = (e1 - knee) / (1.0 - knee);
        let t2 = t * t;
        let t3 = t2 * t;
        e2 = (2.0 * t3 - 3.0 * t2 + 1.0) * knee + (t3 - 2.0 * t2 + t) * (1.0 - knee) + (-2.0 * t3 + 3.0 * t2) * top;
    }
    e2 = min(e2, top);
    let e3 = e2 + black * pow(max(1.0 - e2, 0.0), 4.0);
    let nits = pq_to_nits(vec3<f32>(e3 * peak)).x;
    return rgb * (nits / param32(curve, 5) / brightest);
}

// Light relative to SDR white fitted under `headroom`: by Dolby Vision's
// curve for the shot where `shot` is one (its first float over 0), with
// tone detail by `detail` (`shot_detail`'s, 0 for none), else by HDR10+'s
// for the scene where `scene` is one, else by Plays' curve `tone` (the hdr
// crate's ToneCurve::params), Reinhard's to the video's `peak` relative to
// SDR white, 0 where it isn't known.
fn tone_mapped(
    rgb: vec3<f32>,
    headroom: f32,
    peak: f32,
    scene: array<vec4<f32>, 5>,
    shot: array<vec4<f32>, 8>,
    tone: array<vec4<f32>, 8>,
    detail: vec2<f32>,
) -> vec3<f32> {
    if (shot[0].x > 0.0) {
        return shot_tone_map(rgb, shot, detail);
    }
    if (scene[0].x > 0.0) {
        return scene_tone_map(rgb, headroom, scene);
    }
    if (tone[0].x == 3.0) {
        return shot_tone_map(rgb, tone, vec2<f32>(0.0));
    }
    if (tone[0].x == 2.0) {
        return bt2390_tone_map(rgb, tone);
    }
    return tone_map(rgb, tone[0].y, headroom, peak);
}

// --- Squeezed into a screen's gamut --- //

// A gamut squeeze's table (the hdr crate's GamutSqueeze::table, a texture
// GAMUT_HUES across and GAMUT_INTENSITIES down) at `intensity`, a PQ
// signal, and `hue`, in radians: the screen's edge, as chroma in ICtCp, and
// how hard it squeezes, read across the two nearest intensities and hues,
// round past the last hue to the first, as GamutSqueeze::at.
fn gamut_at(table: texture_2d<f32>, intensity: f32, hue: f32) -> vec2<f32> {
    let last = GAMUT_INTENSITIES - 1.0;
    let down = clamp(intensity * last, 0.0, last);
    let row = min(floor(down), last - 1.0);
    let below = down - row;
    let across = in_one_turn(hue) / 6.2831855 * GAMUT_HUES;
    let column = min(floor(across), GAMUT_HUES - 1.0);
    let past = across - column;
    let next = select(0.0, column + 1.0, column + 1.0 < GAMUT_HUES);
    let first = mix(
        textureLoad(table, vec2<i32>(i32(column), i32(row)), 0).rg,
        textureLoad(table, vec2<i32>(i32(next), i32(row)), 0).rg,
        past,
    );
    let second = mix(
        textureLoad(table, vec2<i32>(i32(column), i32(row) + 1), 0).rg,
        textureLoad(table, vec2<i32>(i32(next), i32(row) + 1), 0).rg,
        past,
    );
    return mix(first, second, below);
}

// `rgb`, BT.709 light relative to a screen's SDR white of `white` nits,
// squeezed from the gamut of the display the video was mastered on into the
// screen's by `table`, as `gamut_at` reads it, as the hdr crate's
// GamutSqueeze::squeezed: in ICtCp, chroma past SQUEEZE_FROM of the way to
// the screen's edge taken toward gray by Reinhard's curve, at its intensity
// and hue. As it is where `white` is 0.
fn gamut_squeezed(rgb: vec3<f32>, white: f32, table: texture_2d<f32>) -> vec3<f32> {
    if (white <= 0.0) {
        return rgb;
    }
    let lms = BT709_TO_LMS * (rgb * white);
    let ictcp = LMS_TO_ICTCP * vec3<f32>(nits_to_pq(lms.x), nits_to_pq(lms.y), nits_to_pq(lms.z));
    let at = gamut_at(table, ictcp.x, atan2(ictcp.z, ictcp.y));
    if (at.y <= 0.0 || at.x <= 0.0) {
        return rgb;
    }
    let toward = length(ictcp.yz) / at.x;
    if (toward <= SQUEEZE_FROM) {
        return rgb;
    }
    let past = toward - SQUEEZE_FROM;
    let scale = (SQUEEZE_FROM + past / (1.0 + past * at.y)) / toward;
    let nits = pq_to_nits(saturate(ICTCP_TO_LMS * vec3<f32>(ictcp.x, ictcp.yz * scale)));
    return LMS_TO_BT709 * nits / white;
}
