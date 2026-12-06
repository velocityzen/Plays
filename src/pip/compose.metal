// Frames made ready for Picture in Picture, a thread a pixel of BGRA, or a
// chroma sample and the luma samples it covers of biplanar 4:2:0 Y'CbCr.
// Each step leaves luma by pixel and chroma by the average of the pixels
// each sample covers, written as codes, which the next reads: Dolby Vision
// reshaped into PQ, gamma bent, then the subtitles laid over. The HDR math
// is the hdr crate's and gpui's shaders.metal's.

#include <metal_stdlib>

using namespace metal;

// Matches `Params` in compose+macos.rs.
struct Params {
  // The matrix's red and blue weights.
  float kr;
  float kb;
  // Black's code and how far white is from it.
  float luma_offset;
  float luma_scale;
  // No color's code and how far the extremes are apart.
  float chroma_offset;
  float chroma_scale;
  // The largest code, and how far up their containers codes sit.
  uint max_code;
  uint shift;
  // A container's code times this is a Dolby Vision sample, as gpui's
  // shader reads it.
  float unit;
  float gamma;
  // 0 for SDR, 1 for PQ, 2 for HLG.
  uint transfer;
  // RESHAPE, BEND and LAY_OVER.
  uint steps;
  // Mirrored first, then turned this many quarter turns clockwise.
  uint mirrored;
  uint turns;
  // The frame made, in pixels.
  uint width;
  uint height;
};

constant uint RESHAPE = 1;
constant uint BEND = 2;
constant uint LAY_OVER = 4;

constant float REFERENCE_WHITE_NITS = 203.0;
constant float HLG_PEAK_NITS = 1000.0;
constant float HLG_GAMMA = 1.2;
constant float PQ_M1 = 2610.0 / 16384.0;
constant float PQ_M2 = 2523.0 / 4096.0 * 128.0;
constant float PQ_C1 = 3424.0 / 4096.0;
constant float PQ_C2 = 2413.0 / 4096.0 * 32.0;
constant float PQ_C3 = 2392.0 / 4096.0 * 32.0;
constant float HLG_A = 0.17883277;
constant float HLG_B = 1.0 - 4.0 * HLG_A;
constant float HLG_C = 0.5599107;
constant float3 BT2020_LUMA = float3(0.2627, 0.6780, 0.0593);
// By rows, as the hdr crate's.
constant float3x3 BT709_TO_BT2020 =
    transpose(float3x3(float3(0.627404, 0.329283, 0.043313),
                       float3(0.069097, 0.919540, 0.011362),
                       float3(0.016391, 0.088013, 0.895595)));

// e^x − 1 for x in −0.21..=0, which Metal has no function for: its series
// to x⁶, within 1.5e-8 of it there.
float expm1_near_zero(float x) {
  return x * (1.0 + x / 2.0 * (1.0 + x / 3.0 * (1.0 + x / 4.0 * (1.0 + x / 5.0 * (1.0 + x / 6.0)))));
}

// As the hdr crate's: 1 − the signal's m2th root worked out apart, as
// taking c1 and c3 times it from numbers near them leaves f32 a few bits
// of a bright signal's light. No signal below c1^m2 (7.3e-7) has any.
float pq_to_nits(float signal) {
  float q = -expm1_near_zero(log(max(saturate(signal), 1e-7)) / PQ_M2);
  return 10000.0 * pow(max((1.0 - PQ_C1) - q, 0.0) / ((PQ_C2 - PQ_C3) + PQ_C3 * q), 1.0 / PQ_M1);
}

float nits_to_pq(float nits) {
  float y = pow(saturate(nits / 10000.0), PQ_M1);
  return pow((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y), PQ_M2);
}

float hlg_to_scene(float signal) {
  float e = saturate(signal);
  return e <= 0.5 ? e * e / 3.0 : (exp((e - HLG_C) / HLG_A) + HLG_B) / 12.0;
}

float scene_to_hlg(float light) {
  float e = saturate(light);
  return e <= 1.0 / 12.0 ? sqrt(3.0 * e) : HLG_A * log(12.0 * e - HLG_B) + HLG_C;
}

float3 hlg_scene_to_nits(float3 rgb) {
  return HLG_PEAK_NITS * pow(max(dot(rgb, BT2020_LUMA), 0.0), HLG_GAMMA - 1.0) * rgb;
}

float3 hlg_nits_to_scene(float3 rgb) {
  float luma = dot(rgb, BT2020_LUMA) / HLG_PEAK_NITS;
  if (luma <= 0.0) {
    return float3(0.0);
  }
  return pow(luma, (1.0 - HLG_GAMMA) / HLG_GAMMA) / HLG_PEAK_NITS * rgb;
}

float srgb_encode(float linear) {
  return linear <= 0.0031308 ? 12.92 * linear
                             : 1.055 * pow(linear, 1.0 / 2.4) - 0.055;
}

float srgb_decode(float signal) {
  return signal <= 0.04045 ? signal / 12.92 : pow((signal + 0.055) / 1.055, 2.4);
}

// An sRGB color as the frames' signal, its white at HDR reference white.
float3 signal_of(float3 srgb, constant Params &p) {
  if (p.transfer == 0) {
    return srgb;
  }
  float3 linear = float3(srgb_decode(srgb.r), srgb_decode(srgb.g), srgb_decode(srgb.b));
  float3 nits = max(BT709_TO_BT2020 * linear, 0.0) * REFERENCE_WHITE_NITS;
  if (p.transfer == 1) {
    return float3(nits_to_pq(nits.r), nits_to_pq(nits.g), nits_to_pq(nits.b));
  }
  float3 scene = hlg_nits_to_scene(nits);
  return float3(scene_to_hlg(scene.r), scene_to_hlg(scene.g), scene_to_hlg(scene.b));
}

// Gamma as the block's shader bends a signal, as Plays' apply_gamma.
float apply_gamma(float signal, float gamma) {
  return sign(signal) * pow(abs(signal), 1.0 / gamma);
}

// Light relative to SDR white, bent in sRGB's encoding of it.
float bent_light(float light, float gamma) {
  return srgb_decode(apply_gamma(srgb_encode(light), gamma));
}

// R', G' or B' with gamma: SDR's as it is, HDR's in sRGB's encoding of its
// light relative to SDR white, as a gray of that signal's light would be.
float bend(float signal, constant Params &p) {
  float s = saturate(signal);
  if (p.transfer == 1) {
    float light = pq_to_nits(s) / REFERENCE_WHITE_NITS;
    return nits_to_pq(bent_light(light, p.gamma) * REFERENCE_WHITE_NITS);
  }
  if (p.transfer == 2) {
    float nits = hlg_scene_to_nits(float3(hlg_to_scene(s))).r;
    float light = bent_light(nits / REFERENCE_WHITE_NITS, p.gamma) * REFERENCE_WHITE_NITS;
    return scene_to_hlg(hlg_nits_to_scene(float3(light)).r);
  }
  return apply_gamma(s, p.gamma);
}

float3 bend3(float3 rgb, constant Params &p) {
  return float3(bend(rgb.r, p), bend(rgb.g, p), bend(rgb.b, p));
}

// The subtitles at a pixel, drawn premultiplied in extended sRGB, as
// premultiplied signal.
float4 subtitle(texture2d<float, access::read> drawn, uint2 at, constant Params &p) {
  if (at.x >= drawn.get_width() || at.y >= drawn.get_height()) {
    return float4(0.0);
  }
  float4 pixel = drawn.read(at);
  float alpha = min(pixel.a, 1.0);
  if (alpha <= 0.0) {
    return float4(0.0);
  }
  float3 color = saturate(pixel.rgb / pixel.a);
  return float4(signal_of(color, p) * alpha, alpha);
}

// Where a sample of a plane `shown` big comes from in the plane as it was:
// turned back, then mirrored back.
uint2 source(uint2 at, uint2 shown, constant Params &p) {
  int x = int(at.x);
  int y = int(at.y);
  int wide = int(shown.x);
  int tall = int(shown.y);
  for (uint turn = 0; turn < p.turns; turn++) {
    int along = x;
    x = y;
    y = wide - 1 - along;
    int was = wide;
    wide = tall;
    tall = was;
  }
  if (p.mirrored != 0) {
    x = wide - 1 - x;
  }
  return uint2(x, y);
}

float luma_of(float3 rgb, constant Params &p) {
  return p.kr * rgb.r + (1.0 - p.kr - p.kb) * rgb.g + p.kb * rgb.b;
}

float2 chroma_of(float3 rgb, constant Params &p) {
  float y = luma_of(rgb, p);
  return float2((rgb.b - y) / (2.0 * (1.0 - p.kb)), (rgb.r - y) / (2.0 * (1.0 - p.kr)));
}

float3 rgb_of(float y, float2 cbcr, constant Params &p) {
  float r = y + 2.0 * (1.0 - p.kr) * cbcr.y;
  float b = y + 2.0 * (1.0 - p.kb) * cbcr.x;
  float g = (y - p.kr * r - p.kb * b) / (1.0 - p.kr - p.kb);
  return float3(r, g, b);
}

float read_luma(uint code, constant Params &p) {
  return (float(code >> p.shift) - p.luma_offset) / p.luma_scale;
}

float2 read_chroma(uint2 codes, constant Params &p) {
  return (float2(codes >> p.shift) - p.chroma_offset) / p.chroma_scale;
}

uint write_code(float value, float offset, float scale, constant Params &p) {
  return uint(clamp(round(offset + value * scale), 0.0, float(p.max_code))) << p.shift;
}

uint write_luma(float value, constant Params &p) {
  return write_code(value, p.luma_offset, p.luma_scale, p);
}

uint2 write_chroma(float2 value, constant Params &p) {
  return uint2(write_code(value.x, p.chroma_offset, p.chroma_scale, p),
               write_code(value.y, p.chroma_offset, p.chroma_scale, p));
}

// Dolby Vision profile 5's reshaping, as gpui's surface_dovi_fragment and
// the hdr crate's ShaderParams, which packs DoviParams.

struct DoviPiece {
  float4 poly;
  float4 mmr[6];
};

struct DoviCurve {
  float4 bounds;
  float4 pivots[2];
  DoviPiece pieces[8];
};

struct DoviParams {
  float4 ipt_to_lms[3];
  float4 lms_to_rgb[3];
  DoviCurve curves[3];
};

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

// A pixel's three samples, reshaped into PQ-encoded BT.2020 R'G'B'.
float3 reshaped(float3 samples, constant DoviParams &dovi) {
  constant DoviCurve *curves = dovi.curves;
  float3 sig = clamp(samples,
                     float3(curves[0].bounds.x, curves[1].bounds.x, curves[2].bounds.x),
                     float3(curves[0].bounds.y, curves[1].bounds.y, curves[2].bounds.y));
  float4 ipt = float4(dovi_reshape(curves[0], sig.x, sig), dovi_reshape(curves[1], sig.y, sig),
                      dovi_reshape(curves[2], sig.z, sig), 1.0);
  float3 lms = saturate(float3(dot(dovi.ipt_to_lms[0], ipt), dot(dovi.ipt_to_lms[1], ipt),
                               dot(dovi.ipt_to_lms[2], ipt)));
  float3 nits = float3(pq_to_nits(lms.x), pq_to_nits(lms.y), pq_to_nits(lms.z));
  float3 rgb = max(float3(dot(dovi.lms_to_rgb[0].xyz, nits), dot(dovi.lms_to_rgb[1].xyz, nits),
                          dot(dovi.lms_to_rgb[2].xyz, nits)),
                   0.0);
  return float3(nits_to_pq(rgb.r), nits_to_pq(rgb.g), nits_to_pq(rgb.b));
}

// Where pixel `at` of `pixels` falls among `samples` spread over the same
// length, centers lined up and held at the edges, as a linear sampler
// reads them: the samples either side, and how far to the second.
float3 between(uint at, uint pixels, uint samples) {
  float last = float(samples - 1);
  float place = clamp((float(at) + 0.5) * float(samples) / float(pixels) - 0.5, 0.0, last);
  uint low = min(uint(place), samples - 1);
  return float3(float(low), float(min(low + 1, samples - 1)), place - float(low));
}

// A chroma pair of the plane as it shows, as Dolby Vision samples.
float2 dovi_chroma(texture2d<uint, access::read> chroma_in, uint2 at, uint2 chroma_size,
                   constant Params &p) {
  return float2(chroma_in.read(source(at, chroma_size, p)).rg) * p.unit;
}

kernel void compose_ycbcr(texture2d<uint, access::read> luma_in [[texture(0)]],
                          texture2d<uint, access::read> chroma_in [[texture(1)]],
                          texture2d<uint, access::write> luma_out [[texture(2)]],
                          texture2d<uint, access::write> chroma_out [[texture(3)]],
                          texture2d<float, access::read> subtitles [[texture(4)]],
                          constant Params &p [[buffer(0)]],
                          constant DoviParams &dovi [[buffer(1)]],
                          uint2 block [[thread_position_in_grid]]) {
  uint2 size = uint2(p.width, p.height);
  uint2 chroma_size = (size + 1) / 2;
  if (block.x >= chroma_size.x || block.y >= chroma_size.y) {
    return;
  }
  uint2 at[4];
  bool here[4];
  uint codes[4];
  for (uint i = 0; i < 4; i++) {
    at[i] = block * 2 + uint2(i % 2, i / 2);
    here[i] = at[i].x < size.x && at[i].y < size.y;
    codes[i] = here[i] ? luma_in.read(source(at[i], size, p)).r : 0;
  }
  uint2 chroma = chroma_in.read(source(block, chroma_size, p)).rg;

  if ((p.steps & RESHAPE) != 0) {
    float3 sum = float3(0.0);
    float count = 0.0;
    for (uint i = 0; i < 4; i++) {
      if (!here[i]) {
        continue;
      }
      float3 across = between(at[i].x, size.x, chroma_size.x);
      float3 down = between(at[i].y, size.y, chroma_size.y);
      float2 above = mix(dovi_chroma(chroma_in, uint2(across.x, down.x), chroma_size, p),
                         dovi_chroma(chroma_in, uint2(across.y, down.x), chroma_size, p),
                         across.z);
      float2 below = mix(dovi_chroma(chroma_in, uint2(across.x, down.y), chroma_size, p),
                         dovi_chroma(chroma_in, uint2(across.y, down.y), chroma_size, p),
                         across.z);
      float2 cbcr = mix(above, below, down.z);
      float3 rgb = reshaped(float3(float(codes[i]) * p.unit, cbcr), dovi);
      codes[i] = write_luma(luma_of(rgb, p), p);
      sum += rgb;
      count += 1.0;
    }
    chroma = write_chroma(chroma_of(sum / count, p), p);
  }

  if ((p.steps & BEND) != 0) {
    float2 cbcr = read_chroma(chroma, p);
    float3 sum = float3(0.0);
    float count = 0.0;
    for (uint i = 0; i < 4; i++) {
      if (!here[i]) {
        continue;
      }
      float3 rgb = bend3(rgb_of(read_luma(codes[i], p), cbcr, p), p);
      codes[i] = write_luma(luma_of(rgb, p), p);
      sum += rgb;
      count += 1.0;
    }
    chroma = write_chroma(chroma_of(sum / count, p), p);
  }

  if ((p.steps & LAY_OVER) != 0) {
    float4 sum = float4(0.0);
    float count = 0.0;
    for (uint i = 0; i < 4; i++) {
      if (!here[i]) {
        continue;
      }
      float4 over = subtitle(subtitles, at[i], p);
      if (over.a > 0.0) {
        codes[i] = write_luma(luma_of(over.rgb, p) + (1.0 - over.a) * read_luma(codes[i], p), p);
      }
      sum += over;
      count += 1.0;
    }
    float4 over = sum / count;
    if (over.a > 0.0) {
      chroma = write_chroma(chroma_of(over.rgb, p) + (1.0 - over.a) * read_chroma(chroma, p), p);
    }
  }

  for (uint i = 0; i < 4; i++) {
    if (here[i]) {
      luma_out.write(uint4(codes[i]), at[i]);
    }
  }
  chroma_out.write(uint4(chroma, 0, 0), block);
}

kernel void compose_bgra(texture2d<float, access::read> pixels_in [[texture(0)]],
                         texture2d<float, access::write> pixels_out [[texture(2)]],
                         texture2d<float, access::read> subtitles [[texture(4)]],
                         constant Params &p [[buffer(0)]],
                         uint2 at [[thread_position_in_grid]]) {
  uint2 size = uint2(p.width, p.height);
  if (at.x >= size.x || at.y >= size.y) {
    return;
  }
  float4 pixel = pixels_in.read(source(at, size, p));
  float3 codes = round(pixel.rgb * 255.0);
  if ((p.steps & BEND) != 0) {
    codes = round(saturate(bend3(codes / 255.0, p)) * 255.0);
  }
  if ((p.steps & LAY_OVER) != 0) {
    float4 over = subtitle(subtitles, at, p);
    if (over.a > 0.0) {
      codes = round(saturate(over.rgb + (1.0 - over.a) * codes / 255.0) * 255.0);
    }
  }
  pixels_out.write(float4(codes / 255.0, pixel.a), at);
}
