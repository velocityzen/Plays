// HDR's light, its curves and Dolby Vision's reshaping, for Metal's shaders:
// the math of the hdr crate, which its tests check this against on the
// GPU. After the constants, which the crate's build script writes.

// --- PQ, HLG and sRGB --- //

// e^x − 1 for x in −0.21..=0, which Metal has no function for: its series
// to x⁶, within 1.5e-8 of it there.
float expm1_near_zero(float x) {
  return x * (1.0 + x / 2.0 * (1.0 + x / 3.0 * (1.0 + x / 4.0 * (1.0 + x / 5.0 * (1.0 + x / 6.0)))));
}

float3 expm1_near_zero(float3 x) {
  return x * (1.0 + x / 2.0 * (1.0 + x / 3.0 * (1.0 + x / 4.0 * (1.0 + x / 5.0 * (1.0 + x / 6.0)))));
}

// PQ's EOTF, as the hdr crate's: 1 − the signal's m2th root worked out
// apart, as taking c1 and c3 times it from numbers near them leaves f32 a
// few bits of a bright signal's light. No signal below c1^m2 (7.3e-7) has
// any.
float pq_to_nits(float signal) {
  float q = -expm1_near_zero(log(max(saturate(signal), 1e-7)) / PQ_M2);
  return PQ_PEAK_NITS * pow(max((1.0 - PQ_C1) - q, 0.0) / ((PQ_C2 - PQ_C3) + PQ_C3 * q), 1.0 / PQ_M1);
}

// As pq_to_nits, for each of three signals, none taken over 1.
float3 pq_to_nits(float3 signal) {
  float3 q = -expm1_near_zero(log(max(signal, 1e-7)) / PQ_M2);
  return PQ_PEAK_NITS * pow(max((1.0 - PQ_C1) - q, 0.0) / ((PQ_C2 - PQ_C3) + PQ_C3 * q), 1.0 / PQ_M1);
}

// PQ's inverse EOTF: nits to a signal in 0..=1.
float nits_to_pq(float nits) {
  float y = pow(saturate(nits / PQ_PEAK_NITS), PQ_M1);
  return pow((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y), PQ_M2);
}

// HLG's inverse OETF: a signal in 0..=1 to scene light in 0..=1.
float hlg_to_scene(float signal) {
  float e = saturate(signal);
  return e <= 0.5 ? e * e / 3.0 : (exp((e - HLG_C) / HLG_A) + HLG_B) / 12.0;
}

// HLG's OETF: scene light in 0..=1 to a signal in 0..=1.
float scene_to_hlg(float light) {
  float e = saturate(light);
  return e <= 1.0 / 12.0 ? sqrt(3.0 * e) : HLG_A * log(12.0 * e - HLG_B) + HLG_C;
}

// HLG's OOTF: scene light in BT.2020 RGB to nits on its nominal display.
float3 hlg_scene_to_nits(float3 rgb) {
  return HLG_PEAK_NITS * pow(max(dot(rgb, BT2020_LUMA), 0.0), HLG_GAMMA - 1.0) * rgb;
}

// HLG's inverse OOTF: nits on its nominal display, in BT.2020 RGB, to scene
// light.
float3 hlg_nits_to_scene(float3 rgb) {
  float luma = dot(rgb, BT2020_LUMA) / HLG_PEAK_NITS;
  if (luma <= 0.0) {
    return float3(0.0);
  }
  return pow(luma, (1.0 - HLG_GAMMA) / HLG_GAMMA) / HLG_PEAK_NITS * rgb;
}

// HLG signals, none taken over 1, to nits on its nominal display.
float3 hlg_to_nits(float3 signal) {
  float3 scene = select((exp((signal - HLG_C) / HLG_A) + HLG_B) / 12.0,
                        signal * signal / 3.0, signal <= 0.5);
  float luma = dot(scene, BT2020_LUMA);
  return HLG_PEAK_NITS * pow(max(luma, 0.0), HLG_GAMMA - 1.0) * scene;
}

// sRGB's encoding of linear light in 0..=1.
float srgb_encode(float linear) {
  return linear <= 0.0031308 ? 12.92 * linear
                             : 1.055 * pow(linear, 1.0 / 2.4) - 0.055;
}

// sRGB's decoding to linear light in 0..=1.
float srgb_decode(float signal) {
  return signal <= 0.04045 ? signal / 12.92 : pow((signal + 0.055) / 1.055, 2.4);
}

// --- Fitted under a screen's headroom --- //

// Reinhard's: unchanged up to the knee, `share` of the headroom, then
// rolled off: reaching the headroom at the video's peak (relative to SDR
// white) if that's known (above 0), easing toward it if not.
float reinhard(float x, float share, float headroom, float peak) {
  float knee = share * headroom;
  if (x <= knee) {
    return x;
  }
  float room = headroom - knee;
  float past = (x - knee) / room;
  if (peak > 0.0) {
    float white = max((peak - knee) / room, 1.0);
    return knee + room * min(past * (1.0 + past / (white * white)) / (1.0 + past), 1.0);
  }
  return knee + room * (1.0 - exp(-past));
}

// The brightest channel follows Reinhard's curve and the others scale with
// it, which keeps the hue.
float3 tone_map(float3 rgb, float share, float headroom, float peak) {
  float brightest = max(rgb.r, max(rgb.g, rgb.b));
  if (brightest <= 0.0) {
    return rgb;
  }
  return rgb * (reinhard(brightest, share, headroom, peak) / brightest);
}

// Light relative to SDR white by HDR10+'s curve for the scene, as a part of
// the headroom: a straight line to the knee, then the Bézier curve in
// Bernstein's form, each term from the one before, from whichever end it's
// nearer. `curve` is as the hdr crate's SceneCurve::params.
float scene_curve(float light, constant float *curve) {
  float x = saturate(light / curve[1]);
  float knee_x = curve[2];
  float knee_y = curve[3];
  if (x <= knee_x && knee_x > 0.0) {
    return x * knee_y / knee_x;
  }
  float t = (x - knee_x) / (1.0 - knee_x);
  int degree = int(curve[0]);
  bool from_end = t > 0.5;
  float near = from_end ? 1.0 - t : t;
  float ratio = near / (1.0 - near);
  float term = pow(1.0 - near, float(degree));
  float sum = 0.0;
  for (int p = 0; p <= degree; p++) {
    int i = from_end ? degree - p : p;
    // Control point i: black, then the curve's floats from the fifth.
    float point = i > 0 ? curve[3 + i] : 0.0;
    sum += term * point;
    term *= float(degree - p) / float(p + 1) * ratio;
  }
  return knee_y + (1.0 - knee_y) * sum;
}

// As tone_map, by HDR10+'s curve for the scene.
float3 scene_tone_map(float3 rgb, float headroom, constant float *curve) {
  float brightest = max(rgb.r, max(rgb.g, rgb.b));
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
float shot_curve_at(float x, constant float *shot) {
  if (shot[0] == 2.0) {
    float x1 = shot[1];
    float x2 = shot[15];
    float x3 = shot[2];
    if (x <= x1) {
      return shot[3] + (x - x1) * shot[16];
    }
    if (x >= x3) {
      return shot[5] + (x - x3) * shot[18];
    }
    bool below = x < x2;
    float xa = below ? x1 : x2;
    float run = (below ? x2 : x3) - xa;
    float ya = below ? shot[3] : shot[4];
    float yb = below ? shot[4] : shot[5];
    float sa = below ? shot[16] : shot[17];
    float sb = below ? shot[17] : shot[18];
    float t = (x - xa) / run;
    float t2 = t * t;
    float t3 = t2 * t;
    return (2.0 * t3 - 3.0 * t2 + 1.0) * ya + (t3 - 2.0 * t2 + t) * run * sa +
           (-2.0 * t3 + 3.0 * t2) * yb + (t3 - t2) * run * sb;
  }
  float low = shot[1];
  float u = clamp(x, low, shot[2]) - low;
  return (shot[3] + shot[4] * u) / (1.0 + shot[5] * u);
}

// `fitted`, BT.709 light relative to the screen's SDR white, its colors'
// saturation changed by a shot's trims, as the hdr crate's `saturated`
// (SMPTE ST 2094-10's equation 9). `shot` is as ShotFit::params.
float3 shot_saturated(float3 fitted, constant float *shot) {
  float gain = shot[12];
  if (gain == 0.0) {
    return fitted;
  }
  float luminance = dot(fitted, BT709_LUMA);
  if (luminance <= 0.0) {
    return fitted;
  }
  float3 ratio = (1.0 + shot[11]) * fitted / luminance;
  float3 saturated = min(fitted * pow(max(ratio, 1e-30), gain), shot[13]);
  return select(fitted, saturated, ratio > 0.0);
}

// An angle in radians, a whole number of turns added to it, in 0..2π.
float in_one_turn(float angle) {
  float turn = 6.2831855;
  return angle - turn * floor(angle / turn);
}

// `rgb`, BT.709 light relative to the screen's SDR white, its chroma in
// ICtCp (BT.2100) scaled and turned by a shot's six-vector trims, each
// mixed between those for the two of BT.709's primaries and secondaries
// either side of its hue, as the hdr crate's `six_vectored` and
// `vector_at`. `shot` is as ShotFit::params.
float3 shot_six_vectored(float3 rgb, constant float *shot) {
  bool none = true;
  for (int i = 20; i < 32; i++) {
    none = none && shot[i] == 0.0;
  }
  if (none) {
    return rgb;
  }
  float white = shot[14];
  float3 lms = BT709_TO_LMS * (rgb * white);
  float3 ictcp = LMS_TO_ICTCP * float3(nits_to_pq(lms.x), nits_to_pq(lms.y), nits_to_pq(lms.z));
  float hue = atan2(ictcp.z, ictcp.y);
  int from = 0;
  float past = 7.0;
  for (int k = 0; k < 6; k++) {
    float round_from = in_one_turn(hue - SIX_VECTOR_HUES[k]);
    if (round_from < past) {
      from = k;
      past = round_from;
    }
  }
  int next = (from + 1) % 6;
  float t = min(past / in_one_turn(SIX_VECTOR_HUES[next] - SIX_VECTOR_HUES[from]), 1.0);
  float2 here = float2(shot[20 + from], shot[26 + from]);
  float2 there = float2(shot[20 + next], shot[26 + next]);
  float2 mixed = here + (there - here) * t;
  float scale = 1.0 + mixed.x;
  float sine = mixed.y;
  float cosine = 1.0 - sine * sine / 2.0;
  float3 turned = float3(ictcp.x, scale * (ictcp.y * cosine - ictcp.z * sine),
                         scale * (ictcp.y * sine + ictcp.z * cosine));
  float3 nits = pq_to_nits(saturate(ICTCP_TO_LMS * turned));
  return min(LMS_TO_BT709 * nits / white, shot[13]);
}

// A PQ signal of a pixel's brightest channel through a shot's curve, then
// its trims between the screen's black and peak, as the hdr crate's
// ShotFit::signal: a PQ signal of the screen's.
float shot_fitted_signal(float x, constant float *shot) {
  float black = shot[6];
  float peak = shot[7];
  float range = peak - black;
  float y = clamp(shot_curve_at(x, shot), black, peak);
  float trimmed = pow(saturate(shot[8] * (y - black) / range + shot[9]), shot[10]);
  return black + trimmed * range;
}

// --- Tone detail --- //

// What a shot's fitting flattens, added back as far as its tone detail
// factor says (US 9,961,237, equations 11 to 14; SMPTE ST 2094-10's Annex
// B.3), as the hdr crate's Detail: how far each pixel's brightest channel
// is fitted down, in PQ, blurred over the picture at its video's size; a
// pixel then gets its own, less the blur, as far as the edge mask keeps
// it. A renderer blurs the differences (`shot_detail_difference`) by
// `shot_detail_blur`, across then down, and hands `shot_tone_map` what
// `shot_detail` gives for each pixel.

// How far a shot's curve and trims take the brightest channel of `rgb`,
// BT.709 light relative to SDR white, down, in PQ. `shot` is as
// ShotFit::params.
float shot_detail_difference(float3 rgb, constant float *shot) {
  float brightest = max(rgb.r, max(rgb.g, rgb.b));
  if (brightest <= 0.0) {
    return 0.0;
  }
  float x = nits_to_pq(brightest * REFERENCE_WHITE_NITS);
  return x - shot_fitted_signal(x, shot);
}

// A pixel's blurred difference, `blurred`, and the share of tone detail it
// keeps by the edge mask, from the blur at the pixels to its left, right,
// top and bottom (`around`): none where the blur's slopes, central
// differences, weighed by DETAIL_EDGES, reach 1.
float2 shot_detail(float blurred, float4 around) {
  float slopes = (abs(around.y - around.x) + abs(around.w - around.z)) / 2.0;
  return float2(blurred, 1.0 - saturate(slopes * DETAIL_EDGES));
}

// `shot_detail` for `position`, a point of the video as parts of its size,
// from `blurred`, its differences blurred at the video's size.
float2 shot_detail_at(texture2d<float> blurred, float2 position) {
  constexpr sampler linear(coord::normalized, address::clamp_to_edge, filter::linear);
  float2 texel = 1.0 / float2(blurred.get_width(), blurred.get_height());
  float4 around = float4(blurred.sample(linear, position - float2(texel.x, 0.0)).r,
                         blurred.sample(linear, position + float2(texel.x, 0.0)).r,
                         blurred.sample(linear, position - float2(0.0, texel.y)).r,
                         blurred.sample(linear, position + float2(0.0, texel.y)).r);
  return shot_detail(blurred.sample(linear, position).r, around);
}

// `position`, a point of a video as parts of its size, held at the middle
// of the nearest texel of `picture`, the part of its frames the picture
// fills (as ShotFit::picture), for a video `size` texels big: where the
// differences tone detail blurs are read, so bars take those of the
// picture's edge and the blur holds there, as the hdr crate's Detail.
float2 shot_detail_held(float2 position, float4 picture, float2 size) {
  float2 first = min(floor(picture.xy * size + 0.5), size - 1.0);
  float2 last = max(floor(picture.zw * size + 0.5) - 1.0, first);
  return clamp(position, (first + 0.5) / size, (last + 0.5) / size);
}

// Tone detail's blur, a pass a way: `from`'s texels blurred across its rows
// by DETAIL_ACROSS, or down its columns by DETAIL_DOWN where `down` isn't
// 0, into `to`, of its size, its edges held.
kernel void shot_detail_blur(texture2d<float, access::read> from [[texture(0)]],
                             texture2d<float, access::write> to [[texture(1)]],
                             constant uint &down [[buffer(0)]],
                             uint2 at [[thread_position_in_grid]]) {
  int2 size = int2(from.get_width(), from.get_height());
  if (int(at.x) >= size.x || int(at.y) >= size.y) {
    return;
  }
  int2 step = down != 0 ? int2(0, 1) : int2(1, 0);
  int taps = down != 0 ? 2 : 5;
  float sum = from.read(at).r * (down != 0 ? DETAIL_DOWN[0] : DETAIL_ACROSS[0]);
  for (int k = 1; k <= taps; k++) {
    float weight = down != 0 ? DETAIL_DOWN[k] : DETAIL_ACROSS[k];
    uint2 before = uint2(clamp(int2(at) - step * k, int2(0), size - 1));
    uint2 after = uint2(clamp(int2(at) + step * k, int2(0), size - 1));
    sum += weight * (from.read(before).r + from.read(after).r);
  }
  to.write(float4(sum, 0.0, 0.0, 0.0), at);
}

// Light relative to SDR white by Dolby Vision's curve for the shot and its
// trims, as the hdr crate's ShotFit: the brightest channel's PQ signal
// through the curve, then the trims between the screen's black and peak,
// then tone detail, by `detail` as `shot_detail` gives it (none for 0),
// the others scaled with it; then the colors' saturation, then the
// six-vector trims. Relative to the screen's SDR white, which Dolby grades
// at 100 nits, so up to the headroom. `shot` is as ShotFit::params.
float3 shot_tone_map(float3 rgb, constant float *shot, float2 detail) {
  float brightest = max(rgb.r, max(rgb.g, rgb.b));
  if (brightest <= 0.0) {
    return rgb;
  }
  float x = nits_to_pq(brightest * REFERENCE_WHITE_NITS);
  float fitted_signal = shot_fitted_signal(x, shot);
  float kept = shot[19] * detail.y;
  float signal = kept > 0.0
      ? clamp(fitted_signal + kept * (x - fitted_signal - detail.x), shot[6], shot[7])
      : fitted_signal;
  float nits = pq_to_nits(float3(signal)).x;
  float3 fitted = rgb * (nits / shot[14] / brightest);
  return shot_six_vectored(shot_saturated(fitted, shot), shot);
}

// Light relative to SDR white by BT.2390's EETF, as the hdr crate's Bt2390:
// the brightest channel's PQ signal, relative to the video's peak's, left
// alone up to the knee, then Hermite's spline to the screen's peak, black
// raised to the screen's; the others scaled with it. `curve` is as
// ToneCurve::params.
float3 bt2390_tone_map(float3 rgb, constant float *curve) {
  float brightest = max(rgb.r, max(rgb.g, rgb.b));
  if (brightest <= 0.0) {
    return rgb;
  }
  float peak = curve[1];
  float black = curve[2];
  float top = curve[3];
  float knee = curve[4];
  float e1 = nits_to_pq(brightest * REFERENCE_WHITE_NITS) / peak;
  float e2 = top;
  if (e1 < knee) {
    e2 = e1;
  } else if (e1 < 1.0) {
    float t = (e1 - knee) / (1.0 - knee);
    float t2 = t * t;
    float t3 = t2 * t;
    e2 = (2.0 * t3 - 3.0 * t2 + 1.0) * knee + (t3 - 2.0 * t2 + t) * (1.0 - knee) +
         (-2.0 * t3 + 3.0 * t2) * top;
  }
  e2 = min(e2, top);
  float e3 = e2 + black * pow(max(1.0 - e2, 0.0), 4.0);
  float nits = pq_to_nits(float3(e3 * peak)).x;
  return rgb * (nits / curve[5] / brightest);
}

// Light relative to SDR white fitted under `headroom`: by Dolby Vision's
// curve for the shot where `shot` is one (its first float over 0), with
// tone detail by `detail` (`shot_detail`'s, 0 for none), else by HDR10+'s
// for the scene where `scene` is one, else by Plays' curve `tone` (the hdr
// crate's ToneCurve::params), Reinhard's to the video's `peak` relative to
// SDR white, 0 where it isn't known.
float3 tone_mapped(float3 rgb, float headroom, float peak, constant float *scene,
                   constant float *shot, constant float *tone, float2 detail) {
  if (shot[0] > 0.0) {
    return shot_tone_map(rgb, shot, detail);
  }
  if (scene[0] > 0.0) {
    return scene_tone_map(rgb, headroom, scene);
  }
  if (tone[0] == 3.0) {
    return shot_tone_map(rgb, tone, float2(0.0));
  }
  if (tone[0] == 2.0) {
    return bt2390_tone_map(rgb, tone);
  }
  return tone_map(rgb, tone[1], headroom, peak);
}

// --- Squeezed into a screen's gamut --- //

// A gamut squeeze's table (the hdr crate's GamutSqueeze::table, a texture
// GAMUT_HUES across and GAMUT_INTENSITIES down) at `intensity`, a PQ
// signal, and `hue`, in radians: the screen's edge, as chroma in ICtCp, and
// how hard it squeezes, read across the two nearest intensities and hues,
// round past the last hue to the first, as GamutSqueeze::at.
float2 gamut_at(texture2d<float> table, float intensity, float hue) {
  float last = GAMUT_INTENSITIES - 1.0;
  float down = clamp(intensity * last, 0.0, last);
  float row = min(floor(down), last - 1.0);
  float below = down - row;
  float across = in_one_turn(hue) / 6.2831855 * GAMUT_HUES;
  float column = min(floor(across), GAMUT_HUES - 1.0);
  float past = across - column;
  float next = column + 1.0 < GAMUT_HUES ? column + 1.0 : 0.0;
  float2 first = mix(table.read(uint2(column, row)).rg, table.read(uint2(next, row)).rg, past);
  float2 second =
      mix(table.read(uint2(column, row + 1.0)).rg, table.read(uint2(next, row + 1.0)).rg, past);
  return mix(first, second, below);
}

// `rgb`, BT.709 light relative to a screen's SDR white of `white` nits,
// squeezed from the gamut of the display the video was mastered on into the
// screen's by `table`, as `gamut_at` reads it, as the hdr crate's
// GamutSqueeze::squeezed: in ICtCp, chroma past SQUEEZE_FROM of the way to
// the screen's edge taken toward gray by Reinhard's curve, at its intensity
// and hue. As it is where `white` is 0.
float3 gamut_squeezed(float3 rgb, float white, texture2d<float> table) {
  if (white <= 0.0) {
    return rgb;
  }
  float3 lms = BT709_TO_LMS * (rgb * white);
  float3 ictcp = LMS_TO_ICTCP * float3(nits_to_pq(lms.x), nits_to_pq(lms.y), nits_to_pq(lms.z));
  float2 at = gamut_at(table, ictcp.x, atan2(ictcp.z, ictcp.y));
  if (at.y <= 0.0 || at.x <= 0.0) {
    return rgb;
  }
  float toward = length(ictcp.yz) / at.x;
  if (toward <= SQUEEZE_FROM) {
    return rgb;
  }
  float past = toward - SQUEEZE_FROM;
  float scale = (SQUEEZE_FROM + past / (1.0 + past * at.y)) / toward;
  float3 nits = pq_to_nits(saturate(ICTCP_TO_LMS * float3(ictcp.x, ictcp.yz * scale)));
  return LMS_TO_BT709 * nits / white;
}

// --- Dolby Vision's reshaping --- //

// Dolby Vision whose pictures are IPT, not YCbCr (profiles 5, 10.0 and 20),
// reshaped by each frame's RPU, as the hdr crate's Reshaping, whose
// ShaderParams packs DoviParams.

// A polynomial's coefficients of x^0, x^1 and x^2, or MMR's constant, then
// MMR's order (0 for a polynomial); MMR's weights for each power: of s0, s1,
// s2, then of s0s1, s0s2, s1s2, s0s1s2.
struct DoviPiece {
  float4 poly;
  float4 mmr[6];
};

// The first and last pivot and the number of pieces; the pivots between
// pieces, padded with 2.
struct DoviCurve {
  float4 bounds;
  float4 pivots[2];
  DoviPiece pieces[8];
};

struct DoviParams {
  // Rows from reshaped IPT (and 1) to PQ-encoded LMS.
  float4 ipt_to_lms[3];
  // Rows from linear LMS to linear BT.2020 RGB.
  float4 lms_to_rgb[3];
  DoviCurve curves[3];
};

// The sample `own` of a pixel whose samples are `sig`, through its
// component's curve.
float dovi_reshape(constant DoviCurve &curve, float own, float3 sig) {
  float4 one = float4(1.0);
  float above = dot(select(float4(0.0), one, own >= curve.pivots[0]), one) +
                dot(select(float4(0.0), one, own >= curve.pivots[1]), one);
  constant DoviPiece &piece = curve.pieces[int(min(above, curve.bounds.z - 1.0))];
  float order = piece.poly.w;
  float value;
  if (order == 0.0) {
    value = (piece.poly.z * own + piece.poly.y) * own + piece.poly.x;
  } else {
    float4 cross = float4(sig.x * sig.y, sig.x * sig.z, sig.y * sig.z, sig.x * sig.y * sig.z);
    value = piece.poly.x + dot(piece.mmr[0].xyz, sig) + dot(piece.mmr[1], cross);
    if (order >= 2.0) {
      float3 sig2 = sig * sig;
      float4 cross2 = cross * cross;
      value += dot(piece.mmr[2].xyz, sig2) + dot(piece.mmr[3], cross2);
      if (order >= 3.0) {
        value += dot(piece.mmr[4].xyz, sig2 * sig) + dot(piece.mmr[5], cross2 * cross);
      }
    }
  }
  return saturate(value);
}

// Dolby Vision's `samples`, each a code over 2^bits, reshaped into linear
// BT.2020 light in nits, as the hdr crate's ShaderParams::light.
float3 dovi_light(float3 samples, constant DoviParams &dovi) {
  constant DoviCurve *curves = dovi.curves;
  float3 sig = clamp(samples,
                     float3(curves[0].bounds.x, curves[1].bounds.x, curves[2].bounds.x),
                     float3(curves[0].bounds.y, curves[1].bounds.y, curves[2].bounds.y));
  float4 ipt = float4(dovi_reshape(curves[0], sig.x, sig), dovi_reshape(curves[1], sig.y, sig),
                      dovi_reshape(curves[2], sig.z, sig), 1.0);
  float3 lms = pq_to_nits(saturate(float3(dot(dovi.ipt_to_lms[0], ipt), dot(dovi.ipt_to_lms[1], ipt),
                                          dot(dovi.ipt_to_lms[2], ipt))));
  return max(float3(dot(dovi.lms_to_rgb[0].xyz, lms), dot(dovi.lms_to_rgb[1].xyz, lms),
                    dot(dovi.lms_to_rgb[2].xyz, lms)),
             0.0);
}
