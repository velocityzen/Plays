// --- Plays: projections --- //

// Plays: see `Projection`: its matrix's rows, and the least W.
struct ProjectionMatrix {
    rows: array<vec4<f32>, 3>,
    least: f32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
}
var<storage, read> b_projections: array<ProjectionMatrix>;

// Plays: a sprite's corner, where it shows in clip space, and how far
// inside each edge of its clip.
struct Projected {
    position: vec4<f32>,
    clip_distances: vec4<f32>,
}

// Plays: a sprite's corner, at `position` in device pixels, drawn through
// `projection`, numbered from 1, if it isn't 0: where it shows in clip
// space, as far off as it is, so what's sampled across the sprite is in
// perspective; and how far inside each edge of `clip_bounds` it shows.
fn project(position: vec2<f32>, projection: u32, clip_bounds: Bounds) -> Projected {
    var w = 1.0;
    var shown = position;
    if (projection != 0u) {
        let matrix = b_projections[projection - 1u];
        let at = vec3<f32>(position, 1.0);
        w = max(dot(matrix.rows[2].xyz, at), matrix.least);
        shown = vec2<f32>(dot(matrix.rows[0].xyz, at), dot(matrix.rows[1].xyz, at)) / w;
    }
    var out = Projected();
    out.position = vec4<f32>(to_device_position_impl(shown).xy * w, 0.0, w);
    out.clip_distances = distance_from_clip_rect_impl(shown, clip_bounds);
    return out;
}
