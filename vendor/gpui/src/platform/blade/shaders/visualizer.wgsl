// Plays: visualizers, each a quad drawn by a shader of its own, which its
// `kind` names (see `Visualizer` and PLAYS.md).

const VISUALIZER_SPEAKER: u32 = 0u;
const VISUALIZER_WAVE: u32 = 1u;

// A color as `Rgba` is: a `vec4` would want a 16-byte boundary.
struct VisualizerColor {
    r: f32,
    g: f32,
    b: f32,
    a: f32,
}

struct Visualizer {
    order: u32,
    kind: u32,
    bounds: Bounds,
    content_mask: Bounds,
    color: Hsla,
    params: array<f32, 4>,
    heights: array<f32, 32>,
    colors: array<VisualizerColor, 4>,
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

// The line and the glow of the wave `id` over its bounds (see
// `VisualizerShader::Wave`), half in `core`: the color at `position`, and
// how much of the pixel it covers.
fn wave(position: vec2<f32>, id: u32, core: vec3<f32>) -> vec4<f32> {
    let bounds = b_visualizers[id].bounds;
    let fill = b_visualizers[id].params[0];
    let scale = b_visualizers[id].params[1];
    let rest = b_visualizers[id].params[2] * scale;
    let headroom = b_visualizers[id].params[3] * scale;
    let across = clamp((position.x - bounds.origin.x) / max(bounds.size.x, 1.0), 0.0, 1.0);

    // A cubic B-spline through the heights, and how steep it is there.
    let along = across * 31.0;
    let at = min(i32(along), 30);
    let t = along - f32(at);
    let a = b_visualizers[id].heights[max(at - 1, 0)];
    let b = b_visualizers[id].heights[at];
    let c = b_visualizers[id].heights[at + 1];
    let d = b_visualizers[id].heights[min(at + 2, 31)];
    let s = 1.0 - t;
    let height = (s * s * s * a + (3.0 * t * t * t - 6.0 * t * t + 4.0) * b
        + (3.0 * s * s * s - 6.0 * s * s + 4.0) * c + t * t * t * d) / 6.0;
    let slope = (-s * s * a + (3.0 * t * t - 4.0 * t) * b + (4.0 * s - 3.0 * s * s) * c + t * t * d) / 2.0;

    // How far below the line the pixel is, in points, straight down, and
    // from the nearest of it: where it's steep that's nearer, but the
    // further away, the less that says.
    let rise = max(bounds.size.y - rest - headroom, 0.0);
    let line = bounds.origin.y + bounds.size.y - rest - rise * height;
    let steep = slope * rise * 31.0 / max(bounds.size.x, 1.0);
    let below = (position.y - line) / scale;
    let near = abs(below) / sqrt(1.0 + steep * steep);
    let leaning = steep / (1.0 + abs(below) / 6.0);
    let away = abs(below) / sqrt(1.0 + leaning * leaning);

    let covered = 1.0 - smoothstep(0.6, 1.6, near);
    var halo = (0.35 + 0.4 * height) * exp(-away / 7.0) + (0.1 + 0.25 * height) * exp(-away / 26.0);
    // It's gone at the top of the bounds, however high the line is.
    halo *= smoothstep(0.0, max(headroom, 1.0), position.y - bounds.origin.y);
    let room = max((bounds.origin.y + bounds.size.y - line) / scale, 1.0);
    let under = select(0.0, fill * pow(max(1.0 - below / room, 0.0), 1.5), below > 0.0);

    let stop = across * 3.0;
    let left_at = min(i32(stop), 2);
    let left = b_visualizers[id].colors[left_at];
    let right = b_visualizers[id].colors[left_at + 1];
    let glow = mix(vec3<f32>(left.r, left.g, left.b), vec3<f32>(right.r, right.g, right.b), smoothstep(0.0, 1.0, stop - f32(left_at)));
    return vec4<f32>(mix(glow, core, 0.5 * covered), 1.0 - (1.0 - covered) * (1.0 - min(halo, 1.0)) * (1.0 - under));
}

@fragment
fn fs_visualizer(input: VisualizerVarying) -> @location(0) vec4<f32> {
    // Alpha clip first, since we don't have `clip_distance`.
    if (any(input.clip_distances < vec4<f32>(0.0))) {
        return vec4<f32>(0.0);
    }

    let visualizer = b_visualizers[input.visualizer_id];
    if (visualizer.kind == VISUALIZER_WAVE) {
        let drawn = wave(input.position.xy, input.visualizer_id, input.color.rgb);
        let color = vec4<f32>(drawn.rgb, input.color.a);
        return blend_color(color, drawn.a * window_shown(input.position.xy));
    }
    var coverage = 0.0;
    switch (visualizer.kind) {
        case VISUALIZER_SPEAKER, default: {
            coverage = speaker(input.position.xy, visualizer.bounds, visualizer.params[0], visualizer.params[1]);
        }
    }
    return blend_color(input.color, coverage * window_shown(input.position.xy));
}
