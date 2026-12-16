// A cast's subtitles drawn into a layer of its frames on the GPU, and
// blended into each frame (`layer+macos.rs`). The layer holds each pixel's
// luma, blue and red differences, premultiplied by its opacity, and the
// opacity, as `Coding::ycbcr` gives them; the math is the CPU's
// (`overlay.rs`, `blend.rs`), in f32, HDR's light by the prelude of Plays'
// crates/hdr, which this file is compiled after (`layer+macos.rs`).
// Drawing finds the bounds of what's drawn, which alone is blended in.

#include <metal_stdlib>
using namespace metal;

// How the frames code color: luma's weights of red and blue, and the
// transfer (`Transfer`): 0 SDR, 1 PQ, 2 HLG.
struct Coding {
  float kr;
  float kb;
  uint transfer;
};

constant uint PQ = 1;
constant uint HLG = 2;
// The scene light giving 75% of HLG's signal, BT.2408's graphics white.
constant float HLG_WHITE = 0.2647;

// An sRGB color, made for SDR in BT.709, in the frames' transfer
// (`Transfer::encode`).
float3 encode(float3 rgb, constant Coding &c) {
  if (c.transfer != PQ && c.transfer != HLG) {
    return rgb;
  }
  float3 light = BT709_TO_BT2020 * pow(rgb, TV_GAMMA);
  if (c.transfer == PQ) {
    // Subtitles' white at BT.2408's graphics white, reference white.
    float3 nits = light * REFERENCE_WHITE_NITS;
    return float3(nits_to_pq(nits.r), nits_to_pq(nits.g), nits_to_pq(nits.b));
  }
  float3 scene = light * HLG_WHITE;
  return float3(scene_to_hlg(scene.r), scene_to_hlg(scene.g), scene_to_hlg(scene.b));
}

// R'G'B' as luma and blue and red differences.
float3 ycbcr(float3 rgb, constant Coding &c) {
  float y = c.kr * rgb.r + (1.0 - c.kr - c.kb) * rgb.g + c.kb * rgb.b;
  return float3(y, (rgb.b - y) / (2.0 * (1.0 - c.kb)), (rgb.r - y) / (2.0 * (1.0 - c.kr)));
}

// Widen `bounds`, the least x and y drawn and one past the most, to take
// in `at` if it's `drawn`: a SIMD group's pixels at once.
void widen(device atomic_uint *bounds, uint2 at, bool drawn) {
  uint2 least = drawn ? at : uint2(UINT_MAX);
  uint2 most = drawn ? at + 1 : uint2(0);
  least = uint2(simd_min(least.x), simd_min(least.y));
  most = uint2(simd_max(most.x), simd_max(most.y));
  if (simd_is_first() && most.x > 0) {
    atomic_fetch_min_explicit(&bounds[0], least.x, memory_order_relaxed);
    atomic_fetch_min_explicit(&bounds[1], least.y, memory_order_relaxed);
    atomic_fetch_max_explicit(&bounds[2], most.x, memory_order_relaxed);
    atomic_fetch_max_explicit(&bounds[3], most.y, memory_order_relaxed);
  }
}

// Nothing drawn.
kernel void clear(texture2d<float, access::write> layer [[texture(0)]],
                  uint2 at [[thread_position_in_grid]]) {
  if (at.x < layer.get_width() && at.y < layer.get_height()) {
    layer.write(float4(0.0), at);
  }
}

// What gpui's renderer drew, each pixel's color in extended sRGB
// premultiplied by its opacity, as the layer holds it.
kernel void text(texture2d<float, access::read> drawn [[texture(0)]],
                 texture2d<float, access::write> layer [[texture(1)]],
                 constant Coding &c [[buffer(0)]],
                 device atomic_uint *bounds [[buffer(1)]],
                 uint2 at [[thread_position_in_grid]]) {
  if (at.x >= layer.get_width() || at.y >= layer.get_height()) {
    return;
  }
  float4 pixel = drawn.read(at);
  float alpha = min(pixel.a, 1.0);
  widen(bounds, at, alpha > 0.0);
  if (alpha <= 0.0) {
    layer.write(float4(0.0), at);
    return;
  }
  float3 color = saturate(pixel.rgb / pixel.a);
  layer.write(float4(ycbcr(encode(color, c), c) * alpha, alpha), at);
}

// One of an image's pixels a frame's pixel takes, and its weight.
struct Tap {
  uint source;
  float weight;
};

// Where an image goes in the frame (`overlay::Placed`): the first pixel it
// may touch, how many it covers across and down, and how many taps each of
// those takes of the image's pixels.
struct Placed {
  uint left;
  uint top;
  uint width;
  uint height;
  uint across;
  uint down;
};

// An image of palette indices scaled into the layer, over what's there:
// its pixels across as each row down first takes them, then down, as
// `blend::patch` scales them.
kernel void image(texture2d<uint, access::read> indices [[texture(0)]],
                  texture2d<float, access::read_write> layer [[texture(1)]],
                  device const float4 *colors [[buffer(0)]],
                  device const Tap *columns [[buffer(1)]],
                  device const Tap *rows [[buffer(2)]],
                  constant Placed &p [[buffer(3)]],
                  device atomic_uint *bounds [[buffer(4)]],
                  uint2 at [[thread_position_in_grid]]) {
  if (at.x >= p.width || at.y >= p.height) {
    return;
  }
  float4 sum = float4(0.0);
  for (uint r = 0; r < p.down; r++) {
    Tap row = rows[at.y * p.down + r];
    if (row.weight <= 0.0) {
      continue;
    }
    float4 line = float4(0.0);
    for (uint k = 0; k < p.across; k++) {
      Tap column = columns[at.x * p.across + k];
      line += colors[indices.read(uint2(column.source, row.source)).r] * column.weight;
    }
    sum += line * row.weight;
  }
  uint2 to = uint2(p.left, p.top) + at;
  widen(bounds, to, sum.a > 0.0);
  float4 under = layer.read(to);
  layer.write(sum + under * (1.0 - sum.a), to);
}

// A frame's limited-range levels (`blend::Levels`), how far up its
// containers its samples sit; the layer's size, the first of its chroma
// samples blended, and where it goes in the frame, even.
struct Levels {
  float black;
  float luma;
  float middle;
  float chroma;
  float most;
  uint shift;
  uint width;
  uint height;
  uint left;
  uint top;
  uint across;
  uint down;
};

// `value`, premultiplied by `alpha`, blended into a sample's `code`, its
// levels `base` (where 0 is) and `span` (`blend::blend_sample`).
uint blended(uint code, float base, float span, float value, float alpha, constant Levels &l) {
  if (alpha <= 0.0) {
    return code;
  }
  float over = base * alpha + span * value;
  float sample = float(code >> l.shift) * (1.0 - alpha) + over;
  return uint(clamp(round(sample), 0.0, l.most)) << l.shift;
}

// The layer blended into a frame's planes, NV12 or P010, in place, each
// read and written through a texture of its own: luma by pixel, chroma by
// the average of the four pixels each sample covers, those in the layer.
// A thread a chroma sample of the layer's, from the first.
kernel void blend(texture2d<uint, access::read> luma_in [[texture(0)]],
                  texture2d<uint, access::read> chroma_in [[texture(1)]],
                  texture2d<uint, access::write> luma_out [[texture(2)]],
                  texture2d<uint, access::write> chroma_out [[texture(3)]],
                  texture2d<float, access::read> layer [[texture(4)]],
                  constant Levels &l [[buffer(0)]],
                  uint2 nth [[thread_position_in_grid]]) {
  uint2 block = uint2(l.left, l.top) + nth;
  uint2 size = uint2(l.width, l.height);
  if (block.x >= (size.x + 1) / 2 || block.y >= (size.y + 1) / 2) {
    return;
  }
  // Where the layer goes in the frame, even.
  uint2 shift = uint2(l.across, l.down);
  float4 sum = float4(0.0);
  for (uint i = 0; i < 4; i++) {
    uint2 at = block * 2 + uint2(i % 2, i / 2);
    if (at.x >= size.x || at.y >= size.y) {
      continue;
    }
    float4 over = layer.read(at);
    uint code = luma_in.read(at + shift).r;
    luma_out.write(uint4(blended(code, l.black, l.luma, over.x, over.w, l)), at + shift);
    sum += over / 4.0;
  }
  uint2 frame_block = block + shift / 2;
  uint2 codes = chroma_in.read(frame_block).rg;
  uint cb = blended(codes.x, l.middle, l.chroma, sum.y, sum.w, l);
  uint cr = blended(codes.y, l.middle, l.chroma, sum.z, sum.w, l);
  chroma_out.write(uint4(cb, cr, 0, 0), frame_block);
}
