// A cast's frame converted for its encoder in one pass, on the GPU: from a
// decoded frame's planes (VideoToolbox's pixel buffer, or a frame in memory
// copied into textures), cropped, scaled, turned and mirrored, fitted in
// with black around it; HDR fitted to SDR, or Dolby Vision's IPT reshaped
// into HDR10 or SDR; luma bent by gamma; the subtitles' layer blended in;
// written as NV12 or P010 into the pixel buffer VideoToolbox encodes.
//
// The HDR functions between the markers are vendor/gpui's shaders.metal's,
// word for word, which a test checks: the same math as Plays' crates/hdr,
// whose tests read their constants there.

#include <metal_stdlib>
using namespace metal;

// From vendor/gpui's shaders.metal: start.
// HDR reference white (BT.2408) is shown as SDR white.
constant float REFERENCE_WHITE_NITS = 203.0;
// HLG is rendered for BT.2100's nominal 1000-nit display, gamma 1.2.
constant float HLG_PEAK_NITS = 1000.0;
constant float HLG_GAMMA = 1.2;

// e^x − 1 for x in −0.21..=0, which Metal has no function for: its series
// to x⁶, within 1.5e-8 of it there.
float3 expm1_near_zero(float3 x) {
  return x * (1.0 + x / 2.0 * (1.0 + x / 3.0 * (1.0 + x / 4.0 * (1.0 + x / 5.0 * (1.0 + x / 6.0)))));
}

// As Plays' crates/hdr: 1 − the signal's m2th root worked out apart, as
// taking c1 and c3 times it from numbers near them leaves f32 a few bits
// of a bright signal's light. No signal below c1^m2 (7.3e-7) has any.
float3 pq_to_nits(float3 signal) {
  const float m1 = 2610.0 / 16384.0;
  const float m2 = 2523.0 / 4096.0 * 128.0;
  const float c1 = 3424.0 / 4096.0;
  const float c2 = 2413.0 / 4096.0 * 32.0;
  const float c3 = 2392.0 / 4096.0 * 32.0;
  float3 q = -expm1_near_zero(log(max(signal, 1e-7)) / m2);
  return 10000.0 * pow(max((1.0 - c1) - q, 0.0) / ((c2 - c3) + c3 * q), 1.0 / m1);
}

float3 hlg_to_nits(float3 signal) {
  const float a = 0.17883277;
  const float b = 1.0 - 4.0 * a;
  const float c = 0.5599107;
  float3 scene = select((exp((signal - c) / a) + b) / 12.0,
                        signal * signal / 3.0, signal <= 0.5);
  float luma = dot(scene, float3(0.2627, 0.6780, 0.0593));
  return HLG_PEAK_NITS * pow(max(luma, 0.0), HLG_GAMMA - 1.0) * scene;
}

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

// The brightest channel follows the curve and the others scale with it,
// which keeps the hue.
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
// nearer (as Plays' crates/hdr works it out).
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

// PQ's inverse EOTF: nits to a signal in 0..=1.
float nits_to_pq(float nits) {
  const float m1 = 2610.0 / 16384.0;
  const float m2 = 2523.0 / 4096.0 * 128.0;
  const float c1 = 3424.0 / 4096.0;
  const float c2 = 2413.0 / 4096.0 * 32.0;
  const float c3 = 2392.0 / 4096.0 * 32.0;
  float y = pow(saturate(nits / 10000.0), m1);
  return pow((c1 + c2 * y) / (1.0 + c3 * y), m2);
}

// Light relative to SDR white by Dolby Vision's curve for the shot and its
// trims, as Plays' crates/hdr/src/shot.rs: the brightest channel's PQ
// signal through the curve, then the trims between the screen's black and
// peak, the others scaled with it; then the colors' saturation (SMPTE ST
// 2094-10's equation 9). Relative to the screen's SDR white, which Dolby
// grades at 100 nits, so up to the headroom.
float3 shot_tone_map(float3 rgb, constant float *shot) {
  float brightest = max(rgb.r, max(rgb.g, rgb.b));
  if (brightest <= 0.0) {
    return rgb;
  }
  float low = shot[1];
  float x = clamp(nits_to_pq(brightest * REFERENCE_WHITE_NITS), low, shot[2]);
  float u = x - low;
  float black = shot[6];
  float peak = shot[7];
  float range = peak - black;
  float y = clamp((shot[3] + shot[4] * u) / (1.0 + shot[5] * u), black, peak);
  float trimmed = pow(saturate(shot[8] * (y - black) / range + shot[9]), shot[10]);
  float nits = pq_to_nits(float3(black + trimmed * range)).x;
  float3 fitted = rgb * (nits / shot[14] / brightest);
  float gain = shot[12];
  if (gain == 0.0) {
    return fitted;
  }
  float luminance = dot(fitted, float3(0.2126, 0.7152, 0.0722));
  if (luminance <= 0.0) {
    return fitted;
  }
  float3 ratio = (1.0 + shot[11]) * fitted / luminance;
  float3 saturated = min(fitted * pow(max(ratio, 1e-30), gain), shot[13]);
  return select(fitted, saturated, ratio > 0.0);
}

// Light relative to SDR white by BT.2390's EETF, as Plays' crates/hdr/src/
// profile.rs: the brightest channel's PQ signal, relative to the video's
// peak's, left alone up to the knee, then Hermite's spline to the screen's
// peak, black raised to the screen's; the others scaled with it.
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

float dovi_reshape(constant DoviCurve &curve, float own, float3 sig) {
  float4 one = float4(1.0);
  float above = dot(select(float4(0.0), one, own >= curve.pivots[0]), one) +
                dot(select(float4(0.0), one, own >= curve.pivots[1]), one);
  constant DoviPiece &piece =
      curve.pieces[int(min(above, curve.bounds.z - 1.0))];
  float order = piece.poly.w;
  float value;
  if (order == 0.0) {
    value = (piece.poly.z * own + piece.poly.y) * own + piece.poly.x;
  } else {
    float4 cross = float4(sig.x * sig.y, sig.x * sig.z, sig.y * sig.z,
                          sig.x * sig.y * sig.z);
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

// From vendor/gpui's shaders.metal: end.

// The pass's own.

// How a frame's converted: matches `Convert` in convert.rs.
struct Convert {
  // Where the picture goes in the frame: its left, top, right and bottom,
  // in luma pixels, black around it.
  uint4 picture;
  // The frame's width and height; the layer's left and top in it.
  uint4 frame;
  // Where something's drawn in the layer, in the frame: its left, top,
  // right and bottom, none where nothing shows.
  uint4 drawn;
  // What's done (0: YCbCr matrixed, 1: HDR fitted to SDR, 2: IPT reshaped
  // and fitted to SDR, 3: IPT reshaped into HDR10); the source's transfer
  // (1: PQ, 2: HLG); its chroma planes (0: none, 1: both in one, 2: one
  // each); how far up its 16 bits a code of the frame sits.
  uint4 kind;
  // From a point in the picture, as parts of its width and height, to
  // where it's sampled in the source's planes, as parts of theirs.
  float4 to_source_x;
  float4 to_source_y;
  // The least and most luma's and chroma's planes are sampled at, as
  // parts of theirs: the middles of the first and last texels of what's
  // kept of the picture, so nothing past it bleeds in.
  float4 luma_bounds;
  float4 chroma_bounds;
  // How far chroma's sampled from luma, as parts of the planes, for
  // where the source's chroma samples sit.
  float4 siting;
  // The source's levels: luma's black and span, chroma's middle and span.
  float4 levels;
  // A luma and a chroma texel to a code; IPT's codes per sample (2^bits);
  // gamma.
  float4 codes;
  // Rows: from the source's YCbCr signals to the frame's (0), or to R'G'B'
  // (1).
  float4 matrix[3];
  // Rows from linear BT.2020 to linear BT.709.
  float4 primaries[3];
  // Rows from the frame's R'G'B' to its YCbCr signals.
  float4 out_matrix[3];
  // The frame's levels: luma's black and span, chroma's middle and span.
  float4 out_levels;
  // The frame's most code; the video's peak relative to SDR white, 0 where
  // it isn't known; 1 over the TV's gamma (BT.1886).
  float4 out_most;
};

// How HDR's fitted to SDR, as `hdr_output` in vendor/gpui's shaders.metal
// takes it under a headroom of 1: Dolby Vision's curve for the shot,
// HDR10+'s for the scene, then Plays' own.
struct Tone {
  float scene_curve[20];
  float shot_curve[16];
  float tone_curve[16];
};

float3 by_rows(constant float4 *rows, float3 v) {
  return float3(dot(rows[0].xyz, v), dot(rows[1].xyz, v), dot(rows[2].xyz, v));
}

// Linear BT.2020 light, relative to SDR white, fitted to SDR as Plays'
// crates/hdr TvMapper fits it: in BT.709's primaries, under SDR white,
// coded for a TV.
float3 fitted_to_sdr(float3 light, constant Convert &c, constant Tone &tone) {
  float3 rgb = by_rows(c.primaries, light);
  if (tone.shot_curve[0] > 0.0) {
    rgb = shot_tone_map(rgb, tone.shot_curve);
  } else if (tone.scene_curve[0] > 0.0) {
    rgb = scene_tone_map(rgb, 1.0, tone.scene_curve);
  } else if (tone.tone_curve[0] == 3.0) {
    rgb = shot_tone_map(rgb, tone.tone_curve);
  } else if (tone.tone_curve[0] == 2.0) {
    rgb = bt2390_tone_map(rgb, tone.tone_curve);
  } else {
    rgb = tone_map(rgb, tone.tone_curve[1], 1.0, c.out_most.y);
  }
  return pow(saturate(rgb), c.out_most.z);
}

// Dolby Vision's IPT `samples`, each a code over 2^bits, reshaped into
// linear BT.2020 light relative to SDR white, as surface_dovi_fragment in
// vendor/gpui's shaders.metal reshapes them.
float3 reshaped(float3 samples, constant DoviParams *dovi) {
  constant DoviCurve *curves = dovi->curves;
  float3 sig = clamp(samples,
                     float3(curves[0].bounds.x, curves[1].bounds.x, curves[2].bounds.x),
                     float3(curves[0].bounds.y, curves[1].bounds.y, curves[2].bounds.y));
  float4 ipt = float4(dovi_reshape(curves[0], sig.x, sig),
                      dovi_reshape(curves[1], sig.y, sig),
                      dovi_reshape(curves[2], sig.z, sig), 1.0);
  float3 lms = pq_to_nits(saturate(float3(dot(dovi->ipt_to_lms[0], ipt),
                                          dot(dovi->ipt_to_lms[1], ipt),
                                          dot(dovi->ipt_to_lms[2], ipt))));
  float3 rgb = max(float3(dot(dovi->lms_to_rgb[0].xyz, lms),
                          dot(dovi->lms_to_rgb[1].xyz, lms),
                          dot(dovi->lms_to_rgb[2].xyz, lms)), 0.0);
  return rgb / REFERENCE_WHITE_NITS;
}

// Where the source is sampled for the frame's point `at`, in luma pixels,
// as parts of the source's planes.
float2 source_at(float2 at, constant Convert &c) {
  float3 p = float3((at - float2(c.picture.xy)) / float2(c.picture.zw - c.picture.xy), 1.0);
  return float2(dot(c.to_source_x.xyz, p), dot(c.to_source_y.xyz, p));
}

// Whether the frame's point `at` is in the picture, not the black around
// it.
bool in_picture(float2 at, constant Convert &c) {
  return all(at >= float2(c.picture.xy)) && all(at < float2(c.picture.zw));
}

// The source's luma code at `s`, as a part of its plane.
float luma_code(float2 s, texture2d<float, access::sample> luma, constant Convert &c) {
  constexpr sampler linear(coord::normalized, address::clamp_to_edge, filter::linear);
  return luma.sample(linear, clamp(s, c.luma_bounds.xy, c.luma_bounds.zw)).r * c.codes.x;
}

// The source's chroma codes at `s`, as parts of its planes.
float2 chroma_codes(float2 s, texture2d<float, access::sample> chroma,
                    texture2d<float, access::sample> chroma2, constant Convert &c) {
  constexpr sampler linear(coord::normalized, address::clamp_to_edge, filter::linear);
  s = clamp(s + c.siting.xy, c.chroma_bounds.xy, c.chroma_bounds.zw);
  if (c.kind.z == 1) {
    return chroma.sample(linear, s).rg * c.codes.y;
  }
  if (c.kind.z == 2) {
    return float2(chroma.sample(linear, s).r, chroma2.sample(linear, s).r) * c.codes.y;
  }
  return float2(c.levels.z);
}

// The frame's YCbCr signals at its point `at` (luma 0 at black and 1 at
// white, chroma around 0), converted as `kind.x` says from HDR or IPT:
// black outside the picture.
float3 converted_at(float2 at,
                    texture2d<float, access::sample> luma,
                    texture2d<float, access::sample> chroma,
                    texture2d<float, access::sample> chroma2,
                    constant Convert &c, constant Tone &tone,
                    constant DoviParams *dovi) {
  if (!in_picture(at, c)) {
    return float3(0.0);
  }
  float2 s = source_at(at, c);
  float3 codes = float3(luma_code(s, luma, c), chroma_codes(s, chroma, chroma2, c));
  if (c.kind.x >= 2) {
    float3 light = reshaped(codes / c.codes.z, dovi);
    if (c.kind.x == 3) {
      float3 nits = light * REFERENCE_WHITE_NITS;
      return by_rows(c.out_matrix,
                     float3(nits_to_pq(nits.r), nits_to_pq(nits.g), nits_to_pq(nits.b)));
    }
    return by_rows(c.out_matrix, fitted_to_sdr(light, c, tone));
  }
  float3 ycbcr = float3((codes.x - c.levels.x) / c.levels.y, (codes.yz - c.levels.z) / c.levels.w);
  float3 signal = saturate(by_rows(c.matrix, ycbcr));
  float3 light = c.kind.y == 2 ? hlg_to_nits(signal) : pq_to_nits(signal);
  return by_rows(c.out_matrix, fitted_to_sdr(light / REFERENCE_WHITE_NITS, c, tone));
}

// `value`, a code, with `over`, premultiplied by `alpha`, blended over it,
// its levels `base` (where 0 is) and `span`, as layer.metal's `blended`.
float blended(float value, float base, float span, float over, float alpha) {
  if (alpha <= 0.0) {
    return value;
  }
  return value * (1.0 - alpha) + base * alpha + span * over;
}

// A code of the frame, rounded, where it sits in its 16 bits.
uint code(float value, constant Convert &c) {
  return uint(clamp(round(value), 0.0, c.out_most.x)) << c.kind.w;
}

// A frame converted, a thread a chroma sample: its four pixels' luma and
// their chroma, the layer blended into each as layer.metal's `blend`
// blends it. Only scaled (`kind.x` 0), chroma's sampled once, at the
// middle of its pixels, as swscale scales it; converted, each pixel's
// chroma, read where it sits, is converted with its luma, and theirs
// averaged.
kernel void convert(texture2d<float, access::sample> luma [[texture(0)]],
                    texture2d<float, access::sample> chroma [[texture(1)]],
                    texture2d<float, access::sample> chroma2 [[texture(2)]],
                    texture2d<float, access::read> layer [[texture(3)]],
                    texture2d<uint, access::write> luma_out [[texture(4)]],
                    texture2d<uint, access::write> chroma_out [[texture(5)]],
                    constant Convert &c [[buffer(0)]],
                    constant Tone &tone [[buffer(1)]],
                    constant DoviParams *dovi [[buffer(2)]],
                    uint2 block [[thread_position_in_grid]]) {
  uint2 size = c.frame.xy;
  if (block.x >= (size.x + 1) / 2 || block.y >= (size.y + 1) / 2) {
    return;
  }
  bool scaled = c.kind.x == 0;
  float2 chroma_sum = float2(0.0);
  float4 over_sum = float4(0.0);
  float count = 0.0;
  float gamma = c.codes.w;
  for (uint i = 0; i < 4; i++) {
    uint2 at = block * 2 + uint2(i % 2, i / 2);
    if (at.x >= size.x || at.y >= size.y) {
      continue;
    }
    float2 middle = float2(at) + 0.5;
    float y = 0.0;
    if (!scaled) {
      float3 signals = converted_at(middle, luma, chroma, chroma2, c, tone, dovi);
      y = signals.x;
      chroma_sum += signals.yz;
    } else if (in_picture(middle, c)) {
      y = (luma_code(source_at(middle, c), luma, c) - c.levels.x) / c.levels.y;
    }
    float4 over = float4(0.0);
    if (at.x >= c.drawn.x && at.y >= c.drawn.y && at.x < c.drawn.z && at.y < c.drawn.w) {
      over = layer.read(at - c.frame.zw);
    }
    float bent = gamma == 1.0 ? y : sign(y) * pow(abs(y), 1.0 / gamma);
    float value = c.out_levels.x + bent * c.out_levels.y;
    value = blended(value, c.out_levels.x, c.out_levels.y, over.x, over.w);
    luma_out.write(uint4(code(value, c)), at);
    count += 1.0;
    over_sum += over / 4.0;
  }
  float2 cbcr = chroma_sum / count;
  if (scaled) {
    float2 middle = float2(block * 2) + 1.0;
    cbcr = in_picture(middle, c)
        ? (chroma_codes(source_at(middle, c), chroma, chroma2, c) - c.levels.z) / c.levels.w
        : float2(0.0);
  }
  cbcr = c.out_levels.z + cbcr * c.out_levels.w;
  float cb = blended(cbcr.x, c.out_levels.z, c.out_levels.w, over_sum.y, over_sum.w);
  float cr = blended(cbcr.y, c.out_levels.z, c.out_levels.w, over_sum.z, over_sum.w);
  chroma_out.write(uint4(code(cb, c), code(cr, c), 0, 0), block);
}
