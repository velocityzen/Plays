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

// How bright a line's glow is `away` points from it: brighter the louder it
// is, `loud` from 0 to 1.
fn halo(away: f32, loud: f32) -> f32 {
    return (0.35 + 0.4 * loud) * exp(-away / 7.0) + (0.1 + 0.25 * loud) * exp(-away / 26.0);
}

// The color of the glow of the visualizer `id`, `across` of the way from its
// left to its right, from 0 to 1.
fn glow(id: u32, across: f32) -> vec3<f32> {
    let stop = clamp(across, 0.0, 1.0) * 3.0;
    let left_at = min(i32(stop), 2);
    let left = b_visualizers[id].colors[left_at];
    let right = b_visualizers[id].colors[left_at + 1];
    return mix(vec3<f32>(left.r, left.g, left.b), vec3<f32>(right.r, right.g, right.b), smoothstep(0.0, 1.0, stop - f32(left_at)));
}

// The rings and the glow of the speaker `id` in the middle of its bounds
// (see `VisualizerShader::Speaker`), half in `core`: the color at
// `position`, and how much of the pixel it covers.
fn speaker(position: vec2<f32>, id: u32, core: vec3<f32>) -> vec4<f32> {
    let bounds = b_visualizers[id].bounds;
    let level = b_visualizers[id].params[0];
    let scale = b_visualizers[id].params[1];
    let fill = b_visualizers[id].params[2];
    let center = bounds.origin + bounds.size / 2.0;
    let across = max(min(bounds.size.x, bounds.size.y), 1.0);
    let radius = max(0.46 * across, 1.0);
    let distance = length(position - center);
    let rim = (0.96 + 0.04 * level) * radius;
    let cone = (0.84 + 0.08 * level) * radius;

    let blur = max(scale, 0.5);
    let covered = max(0.5 * ring(distance, rim, scale, blur), ring(distance, cone, 2.0 * scale, blur));
    // Less of it in the cone, where there's text.
    var light = halo(abs(distance - cone) / scale, level) + 0.5 * halo(abs(distance - rim) / scale, level);
    light *= mix(0.5, 1.0, smoothstep(-12.0, 0.0, (distance - cone) / scale));
    // It's gone at the edges of the bounds, however far out the rim is.
    let beside = bounds.size / 2.0 - abs(position - center);
    light *= smoothstep(0.0, 0.04 * across, min(beside.x, beside.y));
    let inside = select(0.0, fill * pow(distance / cone, 3.0), distance < cone);

    // The rings over the glow, as much of the color as is theirs.
    let drawn = 1.0 - (1.0 - covered) * (1.0 - min(light, 1.0)) * (1.0 - inside);
    let color = glow(id, 0.5 + (position.x - center.x) / (2.0 * radius));
    return vec4<f32>(mix(color, core, 0.5 * covered / max(drawn, 1e-4)), drawn);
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
    var light = halo(away, height);
    // It's gone at the top of the bounds, however high the line is.
    light *= smoothstep(0.0, max(headroom, 1.0), position.y - bounds.origin.y);
    let room = max((bounds.origin.y + bounds.size.y - line) / scale, 1.0);
    let under = select(0.0, fill * pow(max(1.0 - below / room, 0.0), 1.5), below > 0.0);

    return vec4<f32>(mix(glow(id, across), core, 0.5 * covered), 1.0 - (1.0 - covered) * (1.0 - min(light, 1.0)) * (1.0 - under));
}

@fragment
fn fs_visualizer(input: VisualizerVarying) -> @location(0) vec4<f32> {
    // Alpha clip first, since we don't have `clip_distance`.
    if (any(input.clip_distances < vec4<f32>(0.0))) {
        return vec4<f32>(0.0);
    }

    var drawn = vec4<f32>(0.0);
    switch (b_visualizers[input.visualizer_id].kind) {
        case VISUALIZER_WAVE: {
            drawn = wave(input.position.xy, input.visualizer_id, input.color.rgb);
        }
        case VISUALIZER_SPEAKER, default: {
            drawn = speaker(input.position.xy, input.visualizer_id, input.color.rgb);
        }
    }
    let color = vec4<f32>(drawn.rgb, input.color.a);
    return blend_color(color, drawn.a * window_shown(input.position.xy));
}
