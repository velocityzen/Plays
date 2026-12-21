// Plays: blurs (see `BlurLayer` in scene.rs). What's in one is drawn
// alone, blurred by `*_blur_pass` a kernel at a time, across then down,
// and laid over what's under it by `*_blur_lay`.

// What a pass makes, in the viewport's pixels: its `region` (left, top,
// right and bottom), nothing past which is read; how far apart its taps
// are, across and down; how many each way of the middle; and their
// weights from the middle out, four to a vector, as uniforms lay them out.
// As `BlurPassParams` in Rust.
struct BlurPassParams {
    region: vec4<f32>,
    step: vec2<f32>,
    taps: u32,
    pad: u32,
    weights: array<vec4<f32>, 17>,
}
var<uniform> blur_pass: BlurPassParams;
var t_blur_source: texture_2d<f32>;

// Where a blur's laid, in the viewport's pixels (left, top, right and
// bottom), and the clip shape it's laid within. As `BlurLayParams` in Rust.
struct BlurLayParams {
    region: vec4<f32>,
    clip_shape: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
}
var<uniform> blur_lay: BlurLayParams;

struct BlurVarying {
    @builtin(position) position: vec4<f32>,
}

// A corner of `region`, in the viewport's pixels, in clip space.
fn blur_region_vertex(vertex_id: u32, region: vec4<f32>) -> BlurVarying {
    let unit_vertex = vec2<f32>(f32(vertex_id & 1u), 0.5 * f32(vertex_id & 2u));
    let position = mix(region.xy, region.zw, unit_vertex);
    var out = BlurVarying();
    out.position = vec4<f32>(position / globals.viewport_size * vec2<f32>(2.0, -2.0) + vec2<f32>(-1.0, 1.0), 0.0, 1.0);
    return out;
}

@vertex
fn vs_blur_pass(@builtin(vertex_index) vertex_id: u32) -> BlurVarying {
    return blur_region_vertex(vertex_id, blur_pass.region);
}

// Each tap's texel times its weight, none past the region.
@fragment
fn fs_blur_pass(input: BlurVarying) -> @location(0) vec4<f32> {
    let pixel = floor(input.position.xy);
    let taps = i32(blur_pass.taps);
    var sum = vec4<f32>(0.0);
    for (var i = -taps; i <= taps; i++) {
        let at = pixel + blur_pass.step * f32(i);
        if (all(at >= blur_pass.region.xy) && all(at < blur_pass.region.zw)) {
            let tap = u32(abs(i));
            sum += textureLoad(t_blur_source, vec2<i32>(at), 0) * blur_pass.weights[tap / 4u][tap % 4u];
        }
    }
    return sum;
}

@vertex
fn vs_blur_lay(@builtin(vertex_index) vertex_id: u32) -> BlurVarying {
    return blur_region_vertex(vertex_id, blur_lay.region);
}

// What's blurred, premultiplied, as much as its clip shape shows it. What's
// drawn over what's drawn in it adds up its alpha, so past all of it.
@fragment
fn fs_blur_lay(input: BlurVarying) -> @location(0) vec4<f32> {
    let color = textureLoad(t_blur_source, vec2<i32>(floor(input.position.xy)), 0);
    let shown = clip_shape_alpha(input.position.xy, blur_lay.clip_shape) *
        window_shown(input.position.xy);
    return vec4<f32>(color.rgb, min(color.a, 1.0)) * shown;
}

// Plays: shapes (see `BlurLayer` and `Grown` in scene.rs). What's in one is
// drawn alone, each pixel the most of what's drawn over it, premultiplied,
// grown by `*_grow_pass` an ellipse at a time, cut out by what's drawn over
// it then, which takes away as much of it as it covers, and blurred and
// laid over what's under it as a blur is.

// What a pass grows, in the viewport's pixels: its `region` (left, top,
// right and bottom), nothing past which is read, and how far it grows it
// across and down. As `GrowPassParams` in Rust.
struct GrowPassParams {
    region: vec4<f32>,
    grown: vec2<f32>,
    pad: vec2<f32>,
}
var<uniform> grow_pass: GrowPassParams;

@vertex
fn vs_grow_pass(@builtin(vertex_index) vertex_id: u32) -> BlurVarying {
    return blur_region_vertex(vertex_id, grow_pass.region);
}

// The most of what's within an ellipse `grown` wide across and down of each
// pixel, none past the region, as Plays' raster grows shapes: of each row
// it reaches, all of it within it, and the pixels just past it as far as it
// reaches them; of a row past its top or bottom, as much as it reaches it.
// Of what's as much, the first.
@fragment
fn fs_grow_pass(input: BlurVarying) -> @location(0) vec4<f32> {
    let pixel = floor(input.position.xy);
    let region = grow_pass.region;
    let across = grow_pass.grown.x;
    let down = grow_pass.grown.y;
    var most = vec4<f32>(0.0);
    let rows = i32(ceil(down));
    for (var row = 0; row <= rows && most.a < 1.0; row++) {
        var half_width = 0.0;
        var weight = 1.0;
        if (f32(row) <= down) {
            let tall = select(0.0, f32(row) / down, down > 0.0);
            half_width = across * sqrt(max(1.0 - tall * tall, 0.0));
        } else {
            weight = max(down + 1.0 - f32(row), 0.0);
        }
        if (weight <= 0.0) {
            continue;
        }
        let whole = floor(half_width);
        let part = half_width - whole;
        let reach = i32(whole) + select(0, 1, part > 0.0);
        for (var side = -1; side <= 1; side += 2) {
            let y = pixel.y + f32(side * row);
            if ((row == 0 && side > 0) || y < region.y || y >= region.w) {
                continue;
            }
            for (var i = -reach; i <= reach; i++) {
                let x = pixel.x + f32(i);
                if (x < region.x || x >= region.z) {
                    continue;
                }
                let scale = weight * select(1.0, part, f32(abs(i)) > whole);
                let texel = textureLoad(t_blur_source, vec2<i32>(i32(x), i32(y)), 0) * scale;
                if (texel.a > most.a) {
                    most = texel;
                }
            }
        }
    }
    return most;
}
