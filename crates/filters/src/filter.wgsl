// Frames' planes deinterlaced, deblocked and debanded, as `filter.metal` does
// them, sum for sum: each plane a buffer of words holding its samples,
// 8 bits a sample or 16, little-endian, a value sitting `shift` bits up
// its container, rows `stride` words apart. A thread a word, each of its
// samples made in turn.

// A plane's size, and how its samples lie.
struct Plane {
  width: u32,
  height: u32,
  // Words from a row to the next.
  stride: u32,
  // Bytes a sample: one or two.
  bytes: u32,
  // Channels a pixel: one, or two for both chroma interleaved.
  channels: u32,
  shift: u32,
}

// The field a frame is made of: the rows it keeps, 0 for the even ones
// (the top field), and whether it's the frame's second field in time.
struct Field {
  keep: u32,
  second: u32,
}

// How a block edge is smoothed (`Edges` in lib.rs).
struct Edges {
  alpha: i32,
  beta: i32,
  tc0: i32,
  strong: i32,
  chroma: i32,
  most: i32,
}

// How far samples around one may be from it to be averaged (`Bands` in
// lib.rs).
struct Bands {
  limits: vec4<i32>,
}

var<uniform> plane: Plane;
var<uniform> field: Field;
var<uniform> edges: Edges;
var<uniform> bands: Bands;
var<storage, read> before: array<u32>;
var<storage, read> now: array<u32>;
var<storage, read> after: array<u32>;
var<storage, read> source: array<u32>;
var<storage, read_write> made: array<u32>;

// The words a row's samples take.
fn row_words() -> u32 {
  return (plane.width * plane.channels * plane.bytes + 3u) / 4u;
}

// Where channel `c` of the pixel at (x, y), the nearest within the
// plane, is: its word, and how far up it its code sits.
fn place(x: i32, y: i32, c: u32) -> vec2<u32> {
  let px = u32(clamp(x, 0, i32(plane.width) - 1));
  let py = u32(clamp(y, 0, i32(plane.height) - 1));
  let byte = (px * plane.channels + c) * plane.bytes;
  return vec2<u32>(py * plane.stride + byte / 4u, (byte % 4u) * 8u);
}

// The value of the code `bit` bits up `word`.
fn value_in(word: u32, bit: u32) -> i32 {
  let mask = select(0xffffu, 0xffu, plane.bytes == 1u);
  return i32(((word >> bit) & mask) >> plane.shift);
}

fn from_before(x: i32, y: i32, c: u32) -> i32 {
  let at = place(x, y, c);
  return value_in(before[at.x], at.y);
}

fn from_now(x: i32, y: i32, c: u32) -> i32 {
  let at = place(x, y, c);
  return value_in(now[at.x], at.y);
}

fn from_after(x: i32, y: i32, c: u32) -> i32 {
  let at = place(x, y, c);
  return value_in(after[at.x], at.y);
}

fn from_source(x: i32, y: i32, c: u32) -> i32 {
  let at = place(x, y, c);
  return value_in(source[at.x], at.y);
}

// The fields either side in time of the one a frame is made of: the
// frame before's and this one's for the first field, this one's and the
// frame after's for the second.
fn earlier(x: i32, y: i32, c: u32) -> i32 {
  if field.second != 0u {
    return from_now(x, y, c);
  }
  return from_before(x, y, c);
}

fn later(x: i32, y: i32, c: u32) -> i32 {
  if field.second != 0u {
    return from_after(x, y, c);
  }
  return from_now(x, y, c);
}

// A sample of a row the field doesn't have, as yadif makes it: the rows
// above and below in this frame, unless the fields either side in time
// agree, where it's still, its edges followed where they slant.
fn filled(x: i32, y: i32, c: u32) -> i32 {
  let height = i32(plane.height);
  let width = i32(plane.width);
  let up = select(1, -1, y > 0);
  let down = select(-1, 1, y + 1 < height);
  let above = from_now(x, y + up, c);
  let below = from_now(x, y + down, c);
  let was = earlier(x, y, c);
  let will = later(x, y, c);
  let temporal = (was + will) >> 1u;
  let moved = abs(was - will);
  let moved_before = (abs(from_before(x, y + up, c) - above)
                      + abs(from_before(x, y + down, c) - below)) >> 1u;
  let moved_after = (abs(from_after(x, y + up, c) - above)
                     + abs(from_after(x, y + down, c) - below)) >> 1u;
  var diff = max(max(moved >> 1u, moved_before), moved_after);
  var spatial = (above + below) >> 1u;
  if x >= 3 && x < width - 3 {
    var score = abs(from_now(x - 1, y + up, c) - from_now(x - 1, y + down, c))
      + abs(above - below)
      + abs(from_now(x + 1, y + up, c) - from_now(x + 1, y + down, c)) - 1;
    for (var side = 0; side < 2; side++) {
      let way = select(1, -1, side == 0);
      let near = slant(x, y, up, down, c, way);
      if near < score {
        score = near;
        spatial = (from_now(x + way, y + up, c) + from_now(x - way, y + down, c)) >> 1u;
        let far = slant(x, y, up, down, c, 2 * way);
        if far < score {
          score = far;
          spatial = (from_now(x + 2 * way, y + up, c) + from_now(x - 2 * way, y + down, c)) >> 1u;
        }
      }
    }
  }
  if y != 1 && y + 2 != height {
    let b = (earlier(x, y + 2 * up, c) + later(x, y + 2 * up, c)) >> 1u;
    let f = (earlier(x, y + 2 * down, c) + later(x, y + 2 * down, c)) >> 1u;
    let most = max(max(temporal - below, temporal - above), min(b - above, f - below));
    let least = min(min(temporal - below, temporal - above), max(b - above, f - below));
    diff = max(max(diff, least), -most);
  }
  if spatial > temporal + diff {
    spatial = temporal + diff;
  } else if spatial < temporal - diff {
    spatial = temporal - diff;
  }
  return spatial;
}

// How far apart the rows above and below are along a slant `j` pixels
// across from above to below.
fn slant(x: i32, y: i32, up: i32, down: i32, c: u32, j: i32) -> i32 {
  return abs(from_now(x + j - 1, y + up, c) - from_now(x - j - 1, y + down, c))
    + abs(from_now(x + j, y + up, c) - from_now(x - j, y + down, c))
    + abs(from_now(x + j + 1, y + up, c) - from_now(x - j + 1, y + down, c));
}

// A word of a frame of one field of `now`'s: its rows as they are, the
// others filled.
@compute @workgroup_size(16, 16)
fn deinterlace(@builtin(global_invocation_id) id: vec3<u32>) {
  if id.x >= row_words() || id.y >= plane.height {
    return;
  }
  let index = id.y * plane.stride + id.x;
  if (id.y & 1u) == field.keep {
    made[index] = now[index];
    return;
  }
  var word = 0u;
  for (var k = 0u; k < 4u / plane.bytes; k++) {
    let sample = (id.x * 4u) / plane.bytes + k;
    let x = sample / plane.channels;
    if x >= plane.width {
      break;
    }
    let value = u32(filled(i32(x), i32(id.y), sample % plane.channels)) << plane.shift;
    word |= value << (k * plane.bytes * 8u);
  }
  made[index] = word;
}

// The values either side of a block edge, the nearest first.
struct Sides {
  p: array<i32, 4>,
  q: array<i32, 4>,
}

// `sides` smoothed where the step between them is blocking, as H.264's
// loop filter smooths an edge.
fn smoothed(sides: Sides) -> Sides {
  let p0 = sides.p[0];
  let p1 = sides.p[1];
  let p2 = sides.p[2];
  let p3 = sides.p[3];
  let q0 = sides.q[0];
  let q1 = sides.q[1];
  let q2 = sides.q[2];
  let q3 = sides.q[3];
  var changed = sides;
  if !(abs(p0 - q0) < edges.alpha && abs(p1 - p0) < edges.beta && abs(q1 - q0) < edges.beta) {
    return changed;
  }
  if edges.chroma != 0 {
    if edges.strong != 0 {
      changed.p[0] = (2 * p1 + p0 + q1 + 2) >> 2u;
      changed.q[0] = (2 * q1 + q0 + p1 + 2) >> 2u;
    } else {
      let tc = edges.tc0 + 1;
      let delta = clamp(((q0 - p0) * 4 + (p1 - q1) + 4) >> 3u, -tc, tc);
      changed.p[0] = clamp(p0 + delta, 0, edges.most);
      changed.q[0] = clamp(q0 - delta, 0, edges.most);
    }
    return changed;
  }
  let flat_p = abs(p2 - p0) < edges.beta;
  let flat_q = abs(q2 - q0) < edges.beta;
  if edges.strong != 0 {
    let small = abs(p0 - q0) < ((edges.alpha >> 2u) + 2);
    if flat_p && small {
      changed.p[0] = (p2 + 2 * p1 + 2 * p0 + 2 * q0 + q1 + 4) >> 3u;
      changed.p[1] = (p2 + p1 + p0 + q0 + 2) >> 2u;
      changed.p[2] = (2 * p3 + 3 * p2 + p1 + p0 + q0 + 4) >> 3u;
    } else {
      changed.p[0] = (2 * p1 + p0 + q1 + 2) >> 2u;
    }
    if flat_q && small {
      changed.q[0] = (p1 + 2 * p0 + 2 * q0 + 2 * q1 + q2 + 4) >> 3u;
      changed.q[1] = (p0 + q0 + q1 + q2 + 2) >> 2u;
      changed.q[2] = (2 * q3 + 3 * q2 + q1 + q0 + p0 + 4) >> 3u;
    } else {
      changed.q[0] = (2 * q1 + q0 + p1 + 2) >> 2u;
    }
    return changed;
  }
  let tc = edges.tc0 + select(0, 1, flat_p) + select(0, 1, flat_q);
  let delta = clamp(((q0 - p0) * 4 + (p1 - q1) + 4) >> 3u, -tc, tc);
  changed.p[0] = clamp(p0 + delta, 0, edges.most);
  changed.q[0] = clamp(q0 - delta, 0, edges.most);
  let middle = (p0 + q0 + 1) >> 1u;
  if flat_p {
    let nudge = clamp((p2 + middle - (p1 << 1u)) >> 1u, -edges.tc0, edges.tc0);
    changed.p[1] = clamp(p1 + nudge, 0, edges.most);
  }
  if flat_q {
    let nudge = clamp((q2 + middle - (q1 << 1u)) >> 1u, -edges.tc0, edges.tc0);
    changed.q[1] = clamp(q1 + nudge, 0, edges.most);
  }
  return changed;
}

// A sample at `at` along a row (or a column) `span` long, deblocked at
// the edges every 8 samples: the edge it's beside, how far from it, and
// whether after it; `near` if it's near enough one whole either side.
struct Near {
  edge: i32,
  away: i32,
  after: bool,
  near: bool,
}

fn near_edge(at: i32, span: i32) -> Near {
  let offset = at & 7;
  var near = Near(0, 0, false, false);
  if offset <= 2 {
    near = Near(at - offset, offset, true, true);
  } else if offset >= 5 {
    near = Near(at - offset + 8, 7 - offset, false, true);
  }
  near.near = near.near && near.edge >= 8 && near.edge + 4 <= span;
  return near;
}

// A sample of `source` with the edges between blocks side by side
// (`across`) or one above another smoothed.
fn deblocked(x: i32, y: i32, c: u32, across: bool) -> i32 {
  let at = select(y, x, across);
  let span = select(i32(plane.height), i32(plane.width), across);
  let near = near_edge(at, span);
  if !near.near {
    return from_source(x, y, c);
  }
  var sides = Sides(array<i32, 4>(0, 0, 0, 0), array<i32, 4>(0, 0, 0, 0));
  for (var i = 0; i < 4; i++) {
    if across {
      sides.p[i] = from_source(near.edge - 1 - i, y, c);
      sides.q[i] = from_source(near.edge + i, y, c);
    } else {
      sides.p[i] = from_source(x, near.edge - 1 - i, c);
      sides.q[i] = from_source(x, near.edge + i, c);
    }
  }
  var done = smoothed(sides);
  if near.after {
    return done.q[near.away];
  }
  return done.p[near.away];
}

// A word of `source` deblocked, `across` or down.
fn deblock(id: vec3<u32>, across: bool) {
  if id.x >= row_words() || id.y >= plane.height {
    return;
  }
  var word = 0u;
  for (var k = 0u; k < 4u / plane.bytes; k++) {
    let sample = (id.x * 4u) / plane.bytes + k;
    let x = sample / plane.channels;
    if x >= plane.width {
      break;
    }
    let value = u32(deblocked(i32(x), i32(id.y), sample % plane.channels, across)) << plane.shift;
    word |= value << (k * plane.bytes * 8u);
  }
  made[id.y * plane.stride + id.x] = word;
}

// The plane with the edges between blocks side by side smoothed.
@compute @workgroup_size(16, 16)
fn deblock_columns(@builtin(global_invocation_id) id: vec3<u32>) {
  deblock(id, true);
}

// The plane with the edges between blocks one above another smoothed.
@compute @workgroup_size(16, 16)
fn deblock_rows(@builtin(global_invocation_id) id: vec3<u32>) {
  deblock(id, false);
}

// A number that looks random, the same for a place and a round each time,
// so that a still picture stays still.
fn scattered(x: u32, y: u32, round: u32) -> u32 {
  var h = (x * 0x9E3779B1u) ^ (y * 0x85EBCA77u) ^ (round * 0xC2B2AE3Du);
  h ^= h >> 15u;
  h *= 0x2C1B3C6Du;
  h ^= h >> 12u;
  h *= 0x297A2D39u;
  return h ^ (h >> 15u);
}

// A sample of `source` smoothed where it's flat: it becomes the average of
// four around it, the corners of a square turned at random, if each is within
// the limit of it, then of four further off. In quarters of a value, which
// neighbors round up or down in turn.
fn debanded(x: i32, y: i32, c: u32) -> i32 {
  var quarters = from_source(x, y, c) * 4;
  for (var round = 1u; round <= 4u; round++) {
    let limit = bands.limits[round - 1u];
    if limit <= 0 {
      break;
    }
    let h = scattered(u32(x), u32(y), round);
    let reach = 16u * round + 1u;
    let dx = i32(((h & 0xffffu) * reach) >> 16u);
    let dy = i32(((h >> 16u) * reach) >> 16u);
    let around = vec4<i32>(
      from_source(x + dx, y + dy, c),
      from_source(x - dx, y - dy, c),
      from_source(x + dy, y - dx, c),
      from_source(x - dy, y + dx, c),
    );
    if all(abs(around * 4 - quarters) <= vec4<i32>(limit)) {
      quarters = around.x + around.y + around.z + around.w;
    }
  }
  var lifts = vec4<i32>(0, 2, 3, 1);
  let lift = lifts[(u32(y) & 1u) * 2u + (u32(x) & 1u)];
  return (quarters + lift) >> 2u;
}

// The plane with its flat areas smoothed.
@compute @workgroup_size(16, 16)
fn deband(@builtin(global_invocation_id) id: vec3<u32>) {
  if id.x >= row_words() || id.y >= plane.height {
    return;
  }
  var word = 0u;
  for (var k = 0u; k < 4u / plane.bytes; k++) {
    let sample = (id.x * 4u) / plane.bytes + k;
    let x = sample / plane.channels;
    if x >= plane.width {
      break;
    }
    let value = u32(debanded(i32(x), i32(id.y), sample % plane.channels)) << plane.shift;
    word |= value << (k * plane.bytes * 8u);
  }
  made[id.y * plane.stride + id.x] = word;
}
