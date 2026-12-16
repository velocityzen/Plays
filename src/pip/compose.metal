// Frames made ready for Picture in Picture, a thread a pixel of BGRA, or a
// chroma sample and the luma samples it covers of biplanar 4:2:0 Y'CbCr.
// Each step leaves luma by pixel and chroma by the average of the pixels
// each sample covers, written as codes, which the next reads: Dolby Vision
// reshaped into PQ, gamma bent, then the subtitles laid over. HDR's light
// and Dolby Vision's reshaping are the prelude of the hdr crate, which this
// file is compiled after (`compose+macos.rs`), as gpui's shaders.metal is.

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

// A pixel's three samples, reshaped into PQ-encoded BT.2020 R'G'B'.
float3 reshaped(float3 samples, constant DoviParams &dovi) {
  float3 rgb = dovi_light(samples, dovi);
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
