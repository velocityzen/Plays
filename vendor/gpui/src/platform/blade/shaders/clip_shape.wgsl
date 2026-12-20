// --- Plays: clip shapes --- //

// Plays: see `ClipShape`.
struct ClipShape {
    bounds: Bounds,
    start: u32,
    count: u32,
    inverse: u32,
    outer: u32,
    bands: u32,
    rows: u32,
}
var<storage, read> b_clip_shapes: array<ClipShape>;

// Plays: see `ClipEdge`, from `p0` to `p1`.
struct ClipEdge {
    p0: vec2<f32>,
    p1: vec2<f32>,
}
var<storage, read> b_clip_edges: array<ClipEdge>;

// Plays: see `ClipShape::bands`.
var<storage, read> b_clip_bands: array<u32>;

// Plays: how much of the pixel at `position` a clip shape lets show, its
// `shape` numbered from 1 (0 for none, which lets it all show): as much of
// it as the shape's edges cover, or for an inverse one as much as they
// don't. See `ClipShape`.
fn clip_shape_alpha(position: vec2<f32>, shape: u32) -> f32 {
    let corner = floor(position);
    var shown = 1.0;
    // It and each it's within, out to the outermost, each numbered lower.
    var at = shape;
    while (at != 0u) {
        let clip = b_clip_shapes[at - 1u];
        let end = clip.bounds.origin + clip.bounds.size;
        var covered = 0.0;
        if (all(corner + 1.0 > clip.bounds.origin) && all(corner < end)) {
            // The edges its band crosses, the others covering none of its row.
            let band = u32(corner.y - floor(clip.bounds.origin.y)) / clip.rows;
            let first = b_clip_bands[clip.bands + band];
            let last = b_clip_bands[clip.bands + band + 1u];
            var sum = 0.0;
            for (var i = first; i < last; i++) {
                sum += clip_edge_right_of(b_clip_edges[b_clip_bands[i]], corner.x + 1.0, corner.y);
            }
            covered = min(abs(sum), 1.0);
        }
        shown *= select(covered, 1.0 - covered, clip.inverse != 0u);
        at = select(0u, clip.outer, clip.outer < at);
    }
    return shown;
}

// Plays: how much of the row of a pixel from `y` to `y + 1` is right of
// `edge` and left of `right`, the pixel's right side: positive where the
// edge goes down, negative where it goes up.
fn clip_edge_right_of(edge: ClipEdge, right: f32, y: f32) -> f32 {
    var upper = edge.p0;
    var lower = edge.p1;
    var direction = 1.0;
    if (lower.y < upper.y) {
        upper = edge.p1;
        lower = edge.p0;
        direction = -1.0;
    }
    let top = max(upper.y, y);
    let bottom = min(lower.y, y + 1.0);
    let height = bottom - top;
    if (height <= 0.0) {
        return 0.0;
    }
    // How far left of `right` the edge is down the row, found by how far
    // down it that is, which a slope too steep to hold can't give; what of
    // the pixel is right of it is that, no less than none and no more than
    // all of it.
    let across = lower.x - upper.x;
    let tall = lower.y - upper.y;
    let a = right - (upper.x + across * ((top - upper.y) / tall));
    let b = right - (upper.x + across * ((bottom - upper.y) / tall));
    var covered = saturate((a + b) / 2.0);
    if (abs(b - a) > 1e-6) {
        covered = (clip_filled(b) - clip_filled(a)) / (b - a);
    }
    return direction * height * covered;
}

// Plays: the integral of how much of a pixel is covered `left` of its
// right side, none to all of it.
fn clip_filled(left: f32) -> f32 {
    if (left <= 0.0) {
        return 0.0;
    }
    if (left < 1.0) {
        return left * left / 2.0;
    }
    return left - 0.5;
}
