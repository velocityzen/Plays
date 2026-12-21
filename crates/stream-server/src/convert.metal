// A cast's frame converted for its encoder in one pass, on the GPU: from a
// decoded frame's planes (VideoToolbox's pixel buffer, or a frame in memory
// copied into textures), cropped, scaled, turned and mirrored, fitted in
// with black around it; HDR fitted to SDR, or Dolby Vision's IPT reshaped
// into HDR10 or SDR; luma bent by gamma; the subtitles' layer blended in;
// written as NV12 or P010 into the pixel buffer VideoToolbox encodes. A
// shot's tone detail is worked out first, at the picture's size in the
// frame, as the CPU works it out on the picture it scaled
// (`differences`, then the prelude's `shot_detail_blur`).
//
// HDR's light, curves and reshaping are the prelude of Plays' crates/hdr,
// which this file is compiled after (`convert+macos.rs`), as vendor/gpui's
// shaders.metal is.

#include <metal_stdlib>
using namespace metal;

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
  // The source's picture, from its luma plane's top left, as parts of the
  // plane's width and height.
  float4 source;
};

// How HDR's fitted to SDR, as the prelude's `tone_mapped` takes it under a
// headroom of 1: Dolby Vision's curve for the shot, HDR10+'s for the
// scene, then Plays' own.
struct Tone {
  float scene_curve[20];
  float shot_curve[32];
  float tone_curve[32];
  // SDR white in nits where the shot's colors are squeezed into BT.709's
  // gamut, by the table in the `gamut` texture; 0 where they aren't.
  float gamut_white;
  // The part of its frames the shot's picture fills, as hdr's
  // ShotFit::picture, which tone detail is held within.
  float picture[4];
};

float3 by_rows(constant float4 *rows, float3 v) {
  return float3(dot(rows[0].xyz, v), dot(rows[1].xyz, v), dot(rows[2].xyz, v));
}

// Linear BT.2020 light, relative to SDR white, fitted to SDR as Plays'
// crates/hdr TvMapper fits it: in BT.709's primaries, under SDR white,
// with the shot's tone detail by `detail` (the prelude's `shot_detail`),
// its colors squeezed into BT.709's gamut by `gamut`'s table (the
// prelude's `gamut_squeezed`), coded for a TV.
float3 fitted_to_sdr(float3 light, constant Convert &c, constant Tone &tone, float2 detail,
                     texture2d<float> gamut) {
  float3 rgb = by_rows(c.primaries, light);
  rgb = tone_mapped(rgb, 1.0, c.out_most.y, tone.scene_curve, tone.shot_curve, tone.tone_curve,
                    detail);
  rgb = gamut_squeezed(rgb, tone.gamut_white, gamut);
  return pow(saturate(rgb), c.out_most.z);
}

// Dolby Vision's IPT `samples`, each a code over 2^bits, reshaped into
// linear BT.2020 light relative to SDR white, by the prelude's
// `dovi_light`.
float3 reshaped(float3 samples, constant DoviParams *dovi) {
  return dovi_light(samples, *dovi) / REFERENCE_WHITE_NITS;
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

// The source's linear BT.2020 light at `s`, relative to SDR white: HDR's
// (`kind.x` 1), or IPT's reshaped (2 and 3).
float3 source_light(float2 s,
                    texture2d<float, access::sample> luma,
                    texture2d<float, access::sample> chroma,
                    texture2d<float, access::sample> chroma2,
                    constant Convert &c, constant DoviParams *dovi) {
  float3 codes = float3(luma_code(s, luma, c), chroma_codes(s, chroma, chroma2, c));
  if (c.kind.x >= 2) {
    return reshaped(codes / c.codes.z, dovi);
  }
  float3 ycbcr = float3((codes.x - c.levels.x) / c.levels.y, (codes.yz - c.levels.z) / c.levels.w);
  float3 signal = saturate(by_rows(c.matrix, ycbcr));
  float3 light = c.kind.y == 2 ? hlg_to_nits(signal) : pq_to_nits(signal);
  return light / REFERENCE_WHITE_NITS;
}

// The frame's YCbCr signals at its point `at` (luma 0 at black and 1 at
// white, chroma around 0), converted as `kind.x` says from HDR or IPT,
// with tone detail from `detail`, its blur at the picture's size: black
// outside the picture.
float3 converted_at(float2 at,
                    texture2d<float, access::sample> luma,
                    texture2d<float, access::sample> chroma,
                    texture2d<float, access::sample> chroma2,
                    texture2d<float> detail, texture2d<float> gamut,
                    constant Convert &c, constant Tone &tone,
                    constant DoviParams *dovi) {
  if (!in_picture(at, c)) {
    return float3(0.0);
  }
  float3 light = source_light(source_at(at, c), luma, chroma, chroma2, c, dovi);
  if (c.kind.x == 3) {
    float3 nits = light * REFERENCE_WHITE_NITS;
    return by_rows(c.out_matrix,
                   float3(nits_to_pq(nits.r), nits_to_pq(nits.g), nits_to_pq(nits.b)));
  }
  float2 position = (at - float2(c.picture.xy)) / float2(c.picture.zw - c.picture.xy);
  return by_rows(c.out_matrix,
                 fitted_to_sdr(light, c, tone, shot_detail_at(detail, position), gamut));
}

// Tone detail's differences (the prelude's `shot_detail_difference`) at
// each of the picture's pixels in the frame, into `differences`, of its
// size, which the prelude's `shot_detail_blur` then blurs, across then
// down; read within the shot's picture (the prelude's `shot_detail_held`).
kernel void differences(texture2d<float, access::sample> luma [[texture(0)]],
                        texture2d<float, access::sample> chroma [[texture(1)]],
                        texture2d<float, access::sample> chroma2 [[texture(2)]],
                        texture2d<float, access::write> differences [[texture(3)]],
                        constant Convert &c [[buffer(0)]],
                        constant Tone &tone [[buffer(1)]],
                        constant DoviParams *dovi [[buffer(2)]],
                        uint2 p [[thread_position_in_grid]]) {
  if (p.x >= differences.get_width() || p.y >= differences.get_height()) {
    return;
  }
  float2 at = float2(c.picture.xy + p) + 0.5;
  float4 picture = float4(tone.picture[0], tone.picture[1], tone.picture[2], tone.picture[3]);
  float2 plane = float2(luma.get_width(), luma.get_height());
  float2 s = shot_detail_held(source_at(at, c), picture * c.source.xyxy, plane);
  float3 light = source_light(s, luma, chroma, chroma2, c, dovi);
  float3 rgb = by_rows(c.primaries, light);
  differences.write(float4(shot_detail_difference(rgb, tone.shot_curve)), p);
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
                    texture2d<float> detail [[texture(6)]],
                    texture2d<float> gamut [[texture(7)]],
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
      float3 signals = converted_at(middle, luma, chroma, chroma2, detail, gamut, c, tone, dovi);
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
