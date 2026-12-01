// A cast's subtitles drawn into a layer of its frames on the GPU, and
// blended into each frame's planes, imported as DMA-BUFs (`vulkan.rs`), as
// `layer.metal` does on macOS. The layer holds each pixel's luma, blue and
// red differences, premultiplied by its opacity, and the opacity, as
// `Coding::ycbcr` gives them; the math is the CPU's (`overlay.rs`,
// `blend.rs`), in f32. Drawing finds the bounds of what's drawn, which
// alone is blended in.

// How the frames code color: luma's weights of red and blue, and the
// transfer (`Transfer`): 0 SDR, 1 PQ, 2 HLG.
struct Coding {
  kr: f32,
  kb: f32,
  transfer: u32,
}

const PQ: u32 = 1u;
const HLG: u32 = 2u;
// Subtitles' white in PQ, as BT.2408 has graphics white.
const PQ_WHITE_NITS: f32 = 203.0;
// The scene light giving 75% of HLG's signal, BT.2408's graphics white.
const HLG_WHITE: f32 = 0.2647;
// Linear BT.709 light as BT.2020's primaries have it (BT.2087), by column.
const BT709_TO_BT2020 = mat3x3<f32>(vec3<f32>(0.627404, 0.069097, 0.016391),
                                    vec3<f32>(0.329283, 0.919540, 0.088013),
                                    vec3<f32>(0.043313, 0.011362, 0.895595));

// What's drawn: each pixel's luma, blue and red differences,
// premultiplied, and opacity.
var layer: texture_storage_2d<rgba32float, read_write>;
// The bounds of what a pass draws, as it finds them: the least x and y
// drawn, and one past the most.
var<storage, read_write> bounds: array<atomic<u32>, 4>;
// Those a workgroup finds, widened into `bounds` once.
var<workgroup> found: array<atomic<u32>, 4>;

// An sRGB color, made for SDR in BT.709, in the frames' transfer
// (`Transfer::encode`).
fn encode(rgb: vec3<f32>, c: Coding) -> vec3<f32> {
  if c.transfer != PQ && c.transfer != HLG {
    return rgb;
  }
  let light = BT709_TO_BT2020 * pow(rgb, vec3<f32>(2.4));
  if c.transfer == PQ {
    // SMPTE ST 2084's inverse EOTF.
    let m1 = 2610.0 / 16384.0;
    let m2 = 2523.0 / 4096.0 * 128.0;
    let c1 = 3424.0 / 4096.0;
    let c2 = 2413.0 / 128.0;
    let c3 = 2392.0 / 128.0;
    let l = pow(light * PQ_WHITE_NITS / 10000.0, vec3<f32>(m1));
    return pow((c1 + c2 * l) / (1.0 + c3 * l), vec3<f32>(m2));
  }
  // BT.2100's HLG OETF.
  let a = 0.17883277;
  let b = 0.28466892;
  let hc = 0.55991073;
  let l = light * HLG_WHITE;
  var encoded: vec3<f32>;
  for (var i = 0u; i < 3u; i++) {
    if l[i] <= 1.0 / 12.0 {
      encoded[i] = sqrt(3.0 * l[i]);
    } else {
      encoded[i] = a * log(12.0 * l[i] - b) + hc;
    }
  }
  return encoded;
}

// R'G'B' as luma and blue and red differences.
fn ycbcr(rgb: vec3<f32>, c: Coding) -> vec3<f32> {
  let y = c.kr * rgb.r + (1.0 - c.kr - c.kb) * rgb.g + c.kb * rgb.b;
  return vec3<f32>(y, (rgb.b - y) / (2.0 * (1.0 - c.kb)), (rgb.r - y) / (2.0 * (1.0 - c.kr)));
}

// Before a workgroup finds what it draws: nothing found.
fn start_finding(local: u32) {
  if local == 0u {
    atomicStore(&found[0], 0xffffffffu);
    atomicStore(&found[1], 0xffffffffu);
    atomicStore(&found[2], 0u);
    atomicStore(&found[3], 0u);
  }
  workgroupBarrier();
}

// Take in `at` if it's `drawn`.
fn widen(at: vec2<u32>, drawn: bool) {
  if drawn {
    atomicMin(&found[0], at.x);
    atomicMin(&found[1], at.y);
    atomicMax(&found[2], at.x + 1u);
    atomicMax(&found[3], at.y + 1u);
  }
}

// What the workgroup found, widened into `bounds`.
fn finish_finding(local: u32) {
  workgroupBarrier();
  if local == 0u && atomicLoad(&found[2]) > 0u {
    atomicMin(&bounds[0], atomicLoad(&found[0]));
    atomicMin(&bounds[1], atomicLoad(&found[1]));
    atomicMax(&bounds[2], atomicLoad(&found[2]));
    atomicMax(&bounds[3], atomicLoad(&found[3]));
  }
}

// Nothing drawn.
@compute @workgroup_size(16, 16)
fn clear(@builtin(global_invocation_id) id: vec3<u32>) {
  if all(id.xy < textureDimensions(layer)) {
    textureStore(layer, id.xy, vec4<f32>(0.0));
  }
}

// What gpui's renderer drew, each pixel's color in extended sRGB
// premultiplied by its opacity.
var drawn: texture_2d<f32>;
var<uniform> coding: Coding;

// What gpui's renderer drew, as the layer holds it.
@compute @workgroup_size(16, 16)
fn text(@builtin(global_invocation_id) id: vec3<u32>,
        @builtin(local_invocation_index) local: u32) {
  start_finding(local);
  let at = id.xy;
  var shows = false;
  if all(at < textureDimensions(layer)) {
    let pixel = textureLoad(drawn, at, 0);
    let alpha = min(pixel.a, 1.0);
    shows = alpha > 0.0;
    if shows {
      let color = saturate(pixel.rgb / pixel.a);
      textureStore(layer, at, vec4<f32>(ycbcr(encode(color, coding), coding) * alpha, alpha));
    } else {
      textureStore(layer, at, vec4<f32>(0.0));
    }
  }
  widen(at, shows);
  finish_finding(local);
}

// One of an image's pixels a frame's pixel takes, and its weight.
struct Tap {
  source: u32,
  weight: f32,
}

// Where an image goes in the frame (`overlay::Placed`): the first pixel it
// may touch, how many it covers across and down, how many taps each of
// those takes of the image's pixels, and how wide the image is.
struct Placed {
  left: u32,
  top: u32,
  width: u32,
  height: u32,
  across: u32,
  down: u32,
  stride: u32,
}

// The image's palette indices, four to a word, the first in its lowest
// byte.
var<storage, read> indices: array<u32>;
var<storage, read> colors: array<vec4<f32>>;
var<storage, read> columns: array<Tap>;
var<storage, read> rows: array<Tap>;
var<uniform> place: Placed;

fn index(x: u32, y: u32) -> u32 {
  let at = y * place.stride + x;
  return (indices[at / 4u] >> (at % 4u * 8u)) & 0xffu;
}

// An image of palette indices scaled into the layer, over what's there:
// its pixels across as each row down first takes them, then down, as
// `blend::patch` scales them.
@compute @workgroup_size(16, 16)
fn image(@builtin(global_invocation_id) id: vec3<u32>,
         @builtin(local_invocation_index) local: u32) {
  start_finding(local);
  let at = id.xy;
  var shows = false;
  if at.x < place.width && at.y < place.height {
    var sum = vec4<f32>(0.0);
    for (var r = 0u; r < place.down; r++) {
      let row = rows[at.y * place.down + r];
      if row.weight <= 0.0 {
        continue;
      }
      var line = vec4<f32>(0.0);
      for (var k = 0u; k < place.across; k++) {
        let column = columns[at.x * place.across + k];
        line += colors[index(column.source, row.source)] * column.weight;
      }
      sum += line * row.weight;
    }
    let to = vec2<u32>(place.left, place.top) + at;
    shows = sum.a > 0.0;
    let under = textureLoad(layer, to);
    textureStore(layer, to, sum + under * (1.0 - sum.a));
    widen(to, shows);
  }
  finish_finding(local);
}

// A frame's limited-range levels (`blend::Levels`), how far up its
// containers its samples sit, its size, and the first chroma sample of
// those blended.
struct Levels {
  black: f32,
  luma: f32,
  middle: f32,
  chroma: f32,
  most: f32,
  shift: u32,
  width: u32,
  height: u32,
  left: u32,
  top: u32,
}

var<uniform> levels: Levels;
// An NV12 frame's planes.
var luma8: texture_storage_2d<r8uint, read_write>;
var chroma8: texture_storage_2d<rg8uint, read_write>;
// A P010 frame's.
var luma16: texture_storage_2d<r16uint, read_write>;
var chroma16: texture_storage_2d<rg16uint, read_write>;

// `value`, premultiplied by `alpha`, blended into a sample's `code`, its
// levels `base` (where 0 is) and `span` (`blend::blend_sample`).
fn blended(code: u32, base: f32, span: f32, value: f32, alpha: f32) -> u32 {
  if alpha <= 0.0 {
    return code;
  }
  let over = base * alpha + span * value;
  let sample = f32(code >> levels.shift) * (1.0 - alpha) + over;
  return u32(clamp(round(sample), 0.0, levels.most)) << levels.shift;
}

// The chroma sample a thread blends: the first's plus `nth`.
fn sample_at(nth: vec2<u32>) -> vec2<u32> {
  return vec2<u32>(levels.left, levels.top) + nth;
}

fn in_frame(block: vec2<u32>) -> bool {
  return block.x < (levels.width + 1u) / 2u && block.y < (levels.height + 1u) / 2u;
}

// The pixel of `block`'s four `i` is.
fn pixel(block: vec2<u32>, i: u32) -> vec2<u32> {
  return block * 2u + vec2<u32>(i % 2u, i / 2u);
}

fn in_size(at: vec2<u32>) -> bool {
  return at.x < levels.width && at.y < levels.height;
}

// The layer blended into an NV12 frame's planes, in place: luma by pixel,
// chroma by the average of the four pixels each sample covers, those in
// the frame. A thread a chroma sample, from the first.
@compute @workgroup_size(16, 16)
fn blend8(@builtin(global_invocation_id) id: vec3<u32>) {
  let block = sample_at(id.xy);
  if !in_frame(block) {
    return;
  }
  var sum = vec4<f32>(0.0);
  for (var i = 0u; i < 4u; i++) {
    let at = pixel(block, i);
    if !in_size(at) {
      continue;
    }
    let over = textureLoad(layer, at);
    let code = textureLoad(luma8, at).r;
    textureStore(luma8, at, vec4<u32>(blended(code, levels.black, levels.luma, over.x, over.w)));
    sum += over / 4.0;
  }
  let codes = textureLoad(chroma8, block).rg;
  let cb = blended(codes.x, levels.middle, levels.chroma, sum.y, sum.w);
  let cr = blended(codes.y, levels.middle, levels.chroma, sum.z, sum.w);
  textureStore(chroma8, block, vec4<u32>(cb, cr, 0u, 0u));
}

// As `blend8`, into a P010 frame's planes.
@compute @workgroup_size(16, 16)
fn blend16(@builtin(global_invocation_id) id: vec3<u32>) {
  let block = sample_at(id.xy);
  if !in_frame(block) {
    return;
  }
  var sum = vec4<f32>(0.0);
  for (var i = 0u; i < 4u; i++) {
    let at = pixel(block, i);
    if !in_size(at) {
      continue;
    }
    let over = textureLoad(layer, at);
    let code = textureLoad(luma16, at).r;
    textureStore(luma16, at, vec4<u32>(blended(code, levels.black, levels.luma, over.x, over.w)));
    sum += over / 4.0;
  }
  let codes = textureLoad(chroma16, block).rg;
  let cb = blended(codes.x, levels.middle, levels.chroma, sum.y, sum.w);
  let cr = blended(codes.y, levels.middle, levels.chroma, sum.z, sum.w);
  textureStore(chroma16, block, vec4<u32>(cb, cr, 0u, 0u));
}
