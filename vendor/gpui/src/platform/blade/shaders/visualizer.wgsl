// Plays: visualizers, each a quad drawn by a shader of its own, which its
// `kind` names (see `Visualizer` and PLAYS.md).

const VISUALIZER_SPEAKER: u32 = 0u;

struct Visualizer {
    order: u32,
    kind: u32,
    bounds: Bounds,
    content_mask: Bounds,
    color: Hsla,
    params: array<f32, 4>,
}
var<storage, read> b_visualizers: array<Visualizer>;

struct VisualizerVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) color: vec4<f32>,
    @location(1) @interpolate(flat) visualizer_id: u32,
    //TODO: use `clip_distance` once Naga supports it
    @location(3) clip_distances: vec4<f32>,
}

@vertex
fn vs_visualizer(@builtin(vertex_index) vertex_id: u32, @builtin(instance_index) instance_id: u32) -> VisualizerVarying {
    let unit_vertex = vec2<f32>(f32(vertex_id & 1u), 0.5 * f32(vertex_id & 2u));
    let visualizer = b_visualizers[instance_id];

    var out = VisualizerVarying();
    out.position = to_device_position(unit_vertex, visualizer.bounds);
    out.color = hsla_to_rgba(visualizer.color);
    out.visualizer_id = instance_id;
    out.clip_distances = distance_from_clip_rect(unit_vertex, visualizer.bounds, visualizer.content_mask);
    return out;
}

// How much of the pixel `distance` from the middle a ring of `radius`
// covers: `width` wide, its edges blurred over `blur` either side.
fn ring(distance: f32, radius: f32, width: f32, blur: f32) -> f32 {
    let x = distance - radius;
    return smoothstep(-blur, blur, x + width / 2.0) - smoothstep(-blur, blur, x - width / 2.0);
}

// A speaker seen from the front, in the middle of `bounds`, as wide as
// fits: two thin rings, blurred over a point (`scale` device pixels),
// which move out with `level`, from 0 to 1 (as `VisualizerShader::encode`
// clamps it): its basket's rim, a point wide, and inside it its cone's
// edge, two points wide, which moves twice as far. How much of the pixel
// at `position` it covers.
fn speaker(position: vec2<f32>, bounds: Bounds, level: f32, scale: f32) -> f32 {
    let center = bounds.origin + bounds.size / 2.0;
    let radius = max(0.46 * min(bounds.size.x, bounds.size.y), 1.0);
    let distance = length(position - center);
    let blur = max(scale, 0.5);
    let rim = ring(distance, (0.96 + 0.04 * level) * radius, scale, blur);
    let cone = ring(distance, (0.84 + 0.08 * level) * radius, 2.0 * scale, blur);
    return max(rim, cone);
}

@fragment
fn fs_visualizer(input: VisualizerVarying) -> @location(0) vec4<f32> {
    // Alpha clip first, since we don't have `clip_distance`.
    if (any(input.clip_distances < vec4<f32>(0.0))) {
        return vec4<f32>(0.0);
    }

    let visualizer = b_visualizers[input.visualizer_id];
    var coverage = 0.0;
    switch (visualizer.kind) {
        case VISUALIZER_SPEAKER, default: {
            coverage = speaker(input.position.xy, visualizer.bounds, visualizer.params[0], visualizer.params[1]);
        }
    }
    return blend_color(input.color, coverage * window_shown(input.position.xy));
}
