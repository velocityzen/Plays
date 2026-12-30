// Frames' planes deinterlaced, deblocked and debanded, a thread a sample (or the
// pair of chroma samples of an interleaved plane's pixel), each plane a
// texture of unsigned codes: 8 bits a sample, or 16, a value sitting
// `shift` bits up its container. `filter.wgsl` does the same sums for
// Blade, and the tests' reference on the CPU, integer for integer.

#include <metal_stdlib>
using namespace metal;

// A plane's size, and how far up their containers its values sit.
struct Plane {
    int width;
    int height;
    uint shift;
};

// The field a frame is made of: the rows it keeps, 0 for the even ones
// (the top field), and whether it's the frame's second field in time.
struct Field {
    int keep;
    int second;
};

// How a block edge is smoothed (`Edges` in lib.rs).
struct Edges {
    int alpha;
    int beta;
    int tc0;
    int strong;
    int chroma;
    int most;
};

// How far samples around one may be from it to be averaged (`Bands` in
// lib.rs).
struct Bands {
    int limits[4];
};

typedef texture2d<uint, access::read> Codes;
typedef texture2d<uint, access::write> Written;

// A sample's value, channel `c` of the pixel at (x, y), the nearest
// within the plane.
static int value(Codes codes, int x, int y, uint c, constant Plane& plane) {
    uint2 at = uint2(clamp(x, 0, plane.width - 1), clamp(y, 0, plane.height - 1));
    return int(codes.read(at)[c] >> plane.shift);
}

// The fields either side in time of the one a frame is made of, each
// sample of the rows it fills: the frame before's and this one's for the
// first field, this one's and the frame after's for the second.
#define EARLIER(x, y) value(second ? now : before, x, y, c, plane)
#define LATER(x, y) value(second ? after : now, x, y, c, plane)

// A sample of a row the field doesn't have, as yadif makes it: the rows
// above and below in this frame, unless the fields either side in time
// agree, where it's still, its edges followed where they slant.
static int filled(Codes before, Codes now, Codes after, bool second, int x, int y, uint c,
                  constant Plane& plane) {
    // The rows above and below, or the one there is at the picture's edge.
    int up = y > 0 ? -1 : 1;
    int down = y + 1 < plane.height ? 1 : -1;
    int above = value(now, x, y + up, c, plane);
    int below = value(now, x, y + down, c, plane);
    int was = EARLIER(x, y);
    int will = LATER(x, y);
    int temporal = (was + will) >> 1;
    int moved = abs(was - will);
    int moved_before = (abs(value(before, x, y + up, c, plane) - above)
                        + abs(value(before, x, y + down, c, plane) - below)) >> 1;
    int moved_after = (abs(value(after, x, y + up, c, plane) - above)
                       + abs(value(after, x, y + down, c, plane) - below)) >> 1;
    int diff = max(max(moved >> 1, moved_before), moved_after);
    int spatial = (above + below) >> 1;
#define UP(dx) value(now, x + (dx), y + up, c, plane)
#define DOWN(dx) value(now, x + (dx), y + down, c, plane)
    if (x >= 3 && x < plane.width - 3) {
        int score = abs(UP(-1) - DOWN(-1)) + abs(above - below) + abs(UP(1) - DOWN(1)) - 1;
        int slant = abs(UP(-2) - DOWN(0)) + abs(UP(-1) - DOWN(1)) + abs(UP(0) - DOWN(2));
        if (slant < score) {
            score = slant;
            spatial = (UP(-1) + DOWN(1)) >> 1;
            slant = abs(UP(-3) - DOWN(1)) + abs(UP(-2) - DOWN(2)) + abs(UP(-1) - DOWN(3));
            if (slant < score) {
                score = slant;
                spatial = (UP(-2) + DOWN(2)) >> 1;
            }
        }
        slant = abs(UP(0) - DOWN(-2)) + abs(UP(1) - DOWN(-1)) + abs(UP(2) - DOWN(0));
        if (slant < score) {
            score = slant;
            spatial = (UP(1) + DOWN(-1)) >> 1;
            slant = abs(UP(1) - DOWN(-3)) + abs(UP(2) - DOWN(-2)) + abs(UP(3) - DOWN(-1));
            if (slant < score) {
                spatial = (UP(2) + DOWN(-2)) >> 1;
            }
        }
    }
#undef UP
#undef DOWN
    if (y != 1 && y + 2 != plane.height) {
        int b = (EARLIER(x, y + 2 * up) + LATER(x, y + 2 * up)) >> 1;
        int f = (EARLIER(x, y + 2 * down) + LATER(x, y + 2 * down)) >> 1;
        int most = max(max(temporal - below, temporal - above), min(b - above, f - below));
        int least = min(min(temporal - below, temporal - above), max(b - above, f - below));
        diff = max(max(diff, least), -most);
    }
    if (spatial > temporal + diff) {
        spatial = temporal + diff;
    } else if (spatial < temporal - diff) {
        spatial = temporal - diff;
    }
    return spatial;
}

// A frame of one field of `now`'s: its rows as they are, the others
// filled.
kernel void deinterlace(Codes before [[texture(0)]],
                        Codes now [[texture(1)]],
                        Codes after [[texture(2)]],
                        Written made [[texture(3)]],
                        constant Plane& plane [[buffer(0)]],
                        constant Field& field [[buffer(1)]],
                        uint2 at [[thread_position_in_grid]]) {
    int x = int(at.x);
    int y = int(at.y);
    if (x >= plane.width || y >= plane.height) {
        return;
    }
    uint4 codes = now.read(at);
    if ((y & 1) != field.keep) {
        for (uint c = 0; c < 2; c++) {
            int v = filled(before, now, after, field.second != 0, x, y, c, plane);
            codes[c] = uint(v) << plane.shift;
        }
    }
    made.write(codes, at);
}

// The values either side of a block edge, the nearest first, as an edge
// filter changes them.
struct Sides {
    int p[4];
    int q[4];
};

static int within(int v, int least, int most) {
    return clamp(v, least, most);
}

// `sides` smoothed where the step between them is blocking, as H.264's
// loop filter smooths an edge.
static Sides smoothed(Sides sides, constant Edges& edges) {
    int p0 = sides.p[0], p1 = sides.p[1], p2 = sides.p[2], p3 = sides.p[3];
    int q0 = sides.q[0], q1 = sides.q[1], q2 = sides.q[2], q3 = sides.q[3];
    if (!(abs(p0 - q0) < edges.alpha && abs(p1 - p0) < edges.beta && abs(q1 - q0) < edges.beta)) {
        return sides;
    }
    Sides made = sides;
    if (edges.chroma != 0) {
        if (edges.strong != 0) {
            made.p[0] = (2 * p1 + p0 + q1 + 2) >> 2;
            made.q[0] = (2 * q1 + q0 + p1 + 2) >> 2;
        } else {
            int tc = edges.tc0 + 1;
            int delta = within(((q0 - p0) * 4 + (p1 - q1) + 4) >> 3, -tc, tc);
            made.p[0] = within(p0 + delta, 0, edges.most);
            made.q[0] = within(q0 - delta, 0, edges.most);
        }
        return made;
    }
    bool flat_p = abs(p2 - p0) < edges.beta;
    bool flat_q = abs(q2 - q0) < edges.beta;
    if (edges.strong != 0) {
        bool small = abs(p0 - q0) < ((edges.alpha >> 2) + 2);
        if (flat_p && small) {
            made.p[0] = (p2 + 2 * p1 + 2 * p0 + 2 * q0 + q1 + 4) >> 3;
            made.p[1] = (p2 + p1 + p0 + q0 + 2) >> 2;
            made.p[2] = (2 * p3 + 3 * p2 + p1 + p0 + q0 + 4) >> 3;
        } else {
            made.p[0] = (2 * p1 + p0 + q1 + 2) >> 2;
        }
        if (flat_q && small) {
            made.q[0] = (p1 + 2 * p0 + 2 * q0 + 2 * q1 + q2 + 4) >> 3;
            made.q[1] = (p0 + q0 + q1 + q2 + 2) >> 2;
            made.q[2] = (2 * q3 + 3 * q2 + q1 + q0 + p0 + 4) >> 3;
        } else {
            made.q[0] = (2 * q1 + q0 + p1 + 2) >> 2;
        }
        return made;
    }
    int tc = edges.tc0 + int(flat_p) + int(flat_q);
    int delta = within(((q0 - p0) * 4 + (p1 - q1) + 4) >> 3, -tc, tc);
    made.p[0] = within(p0 + delta, 0, edges.most);
    made.q[0] = within(q0 - delta, 0, edges.most);
    int middle = (p0 + q0 + 1) >> 1;
    if (flat_p) {
        made.p[1] = within(p1 + within((p2 + middle - (p1 << 1)) >> 1, -edges.tc0, edges.tc0), 0, edges.most);
    }
    if (flat_q) {
        made.q[1] = within(q1 + within((q2 + middle - (q1 << 1)) >> 1, -edges.tc0, edges.tc0), 0, edges.most);
    }
    return made;
}

// A sample at `at` along a row (or a column), `length` long, deblocked
// at the edges every 8 samples: the edge it's beside, the side it's on
// and how far from it, if it's near enough one that's whole either side.
struct Near {
    int edge;
    int from;
    bool after;
};

static bool near_edge(int at, int length, thread Near& near) {
    int offset = at & 7;
    if (offset <= 2) {
        near.edge = at - offset;
        near.from = offset;
        near.after = true;
    } else if (offset >= 5) {
        near.edge = at - offset + 8;
        near.from = 7 - offset;
        near.after = false;
    } else {
        return false;
    }
    return near.edge >= 8 && near.edge + 4 <= length;
}

// The plane with the edges between blocks side by side smoothed.
kernel void deblock_columns(Codes from [[texture(0)]],
                            Written made [[texture(1)]],
                            constant Plane& plane [[buffer(0)]],
                            constant Edges& edges [[buffer(1)]],
                            uint2 at [[thread_position_in_grid]]) {
    int x = int(at.x);
    int y = int(at.y);
    if (x >= plane.width || y >= plane.height) {
        return;
    }
    uint4 codes = from.read(at);
    Near near;
    if (near_edge(x, plane.width, near)) {
        for (uint c = 0; c < 2; c++) {
            Sides sides;
            for (int i = 0; i < 4; i++) {
                sides.p[i] = value(from, near.edge - 1 - i, y, c, plane);
                sides.q[i] = value(from, near.edge + i, y, c, plane);
            }
            Sides done = smoothed(sides, edges);
            int v = near.after ? done.q[near.from] : done.p[near.from];
            codes[c] = uint(v) << plane.shift;
        }
    }
    made.write(codes, at);
}

// The plane with the edges between blocks one above another smoothed.
kernel void deblock_rows(Codes from [[texture(0)]],
                         Written made [[texture(1)]],
                         constant Plane& plane [[buffer(0)]],
                         constant Edges& edges [[buffer(1)]],
                         uint2 at [[thread_position_in_grid]]) {
    int x = int(at.x);
    int y = int(at.y);
    if (x >= plane.width || y >= plane.height) {
        return;
    }
    uint4 codes = from.read(at);
    Near near;
    if (near_edge(y, plane.height, near)) {
        for (uint c = 0; c < 2; c++) {
            Sides sides;
            for (int i = 0; i < 4; i++) {
                sides.p[i] = value(from, x, near.edge - 1 - i, c, plane);
                sides.q[i] = value(from, x, near.edge + i, c, plane);
            }
            Sides done = smoothed(sides, edges);
            int v = near.after ? done.q[near.from] : done.p[near.from];
            codes[c] = uint(v) << plane.shift;
        }
    }
    made.write(codes, at);
}

// A number that looks random, the same for a place and a round each time,
// so that a still picture stays still.
static uint scattered(uint2 at, uint round) {
    uint h = at.x * 0x9E3779B1u ^ at.y * 0x85EBCA77u ^ round * 0xC2B2AE3Du;
    h ^= h >> 15;
    h *= 0x2C1B3C6Du;
    h ^= h >> 12;
    h *= 0x297A2D39u;
    return h ^ (h >> 15);
}

// Both channels of the pixel at `at`, the nearest within the plane.
static int2 values_at(Codes codes, int2 at, constant Plane& plane) {
    uint2 near = uint2(clamp(at, int2(0), int2(plane.width, plane.height) - 1));
    return int2(codes.read(near).xy >> plane.shift);
}

// The plane with its flat areas smoothed: a sample becomes the average of
// four around it, the corners of a square turned at random, if each is within
// the limit of it, then of four further off. In quarters of a value, which
// neighbors round up or down in turn.
kernel void deband(Codes from [[texture(0)]],
                   Written made [[texture(1)]],
                   constant Plane& plane [[buffer(0)]],
                   constant Bands& bands [[buffer(1)]],
                   uint2 at [[thread_position_in_grid]]) {
    int2 here = int2(at);
    if (here.x >= plane.width || here.y >= plane.height) {
        return;
    }
    uint4 codes = from.read(at);
    int2 quarters = int2(codes.xy >> plane.shift) * 4;
    for (uint round = 1; round <= 4 && bands.limits[round - 1] > 0; round++) {
        uint h = scattered(at, round);
        uint reach = 16 * round + 1;
        int dx = int(((h & 0xffff) * reach) >> 16);
        int dy = int(((h >> 16) * reach) >> 16);
        int2 a = values_at(from, here + int2(dx, dy), plane);
        int2 b = values_at(from, here - int2(dx, dy), plane);
        int2 c = values_at(from, here + int2(dy, -dx), plane);
        int2 d = values_at(from, here - int2(dy, -dx), plane);
        int2 away = max(max(abs(a * 4 - quarters), abs(b * 4 - quarters)),
                        max(abs(c * 4 - quarters), abs(d * 4 - quarters)));
        quarters = select(quarters, a + b + c + d, away <= bands.limits[round - 1]);
    }
    const int lifts[4] = {0, 2, 3, 1};
    int lift = lifts[(at.y & 1) * 2 + (at.x & 1)];
    codes.xy = uint2((quarters + lift) >> 2) << plane.shift;
    made.write(codes, at);
}
