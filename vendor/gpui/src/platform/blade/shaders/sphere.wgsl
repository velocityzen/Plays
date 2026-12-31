// --- Plays: views into spheres --- //

// Plays: see `SphereView`.
struct SphereView {
    forward: vec4<f32>,
    across: vec4<f32>,
    down: vec4<f32>,
    covers: vec4<f32>,
    // How its picture is mapped, as `SphereMapping` numbers it.
    mapping: u32,
    pad0: u32,
    pad1: u32,
    pad2: u32,
}

// Plays: see `Content`.
struct Content {
    sphere: SphereView,
    part: ContentTransform,
}

// Plays: the views into spheres that images are drawn with.
var<storage, read> b_spheres: array<Content>;

// Plays: where a fragment samples its picture: at `position`, with `mixed` of
// what's at `beyond`, across the seam at the back of a sphere. It shows as
// much of that as `shown` says, and black for the rest.
struct SphereSample {
    position: vec2<f32>,
    beyond: vec2<f32>,
    mixed: f32,
    shown: f32,
}

// Plays: the same as `shaders/sphere.metal`'s, whose comments say what each
// part does, and as Plays' `sphere::sampled` on the CPU: where a direction is
// on the face of a cube (xy), and the face's column and row (zw).
fn cube_point(toward: vec3<f32>) -> vec4<f32> {
    let size = abs(toward);
    let front = vec4<f32>(vec2<f32>(toward.x * sign(toward.z), toward.y) / max(size.z, 1e-9),
        select(2.0, 1.0, toward.z >= 0.0), 1.0);
    let side = vec4<f32>(vec2<f32>(-toward.z * sign(toward.x), toward.y) / max(size.x, 1e-9),
        select(1.0, 0.0, toward.x >= 0.0), 0.0);
    let pole = vec4<f32>(vec2<f32>(-toward.x, toward.z * sign(toward.y)) / max(size.y, 1e-9),
        select(vec2<f32>(2.0, 0.0), vec2<f32>(0.0, 1.0), toward.y >= 0.0));
    let around = select(pole, side, size.x >= size.y);
    return select(around, front, size.z >= size.x && size.z >= size.y);
}

fn sphere_sample(unit: vec2<f32>, view: SphereView, texels: vec2<f32>) -> SphereSample {
    let off = unit * 2.0 - 1.0;
    let toward = view.forward.xyz + off.x * view.across.xyz + off.y * view.down.xyz;
    let margin = min(1.0 / texels, vec2<f32>(0.25));
    var at = vec2<f32>(0.5);
    var beyond = vec2<f32>(0.5);
    var mixed = 0.0;
    var outside = -1.0;
    if (view.mapping == 2u) {
        let point = cube_point(toward);
        let held = min(margin * vec2<f32>(3.0, 2.0), vec2<f32>(0.25));
        let within = clamp(0.5 + 0.5 * point.xy * view.covers.xy, held, 1.0 - held);
        at = (point.zw + within) / vec2<f32>(3.0, 2.0);
        beyond = at;
    } else if (view.mapping == 3u) {
        let aside = length(toward.xy);
        let reach = atan2(aside, toward.z) / view.covers.x;
        at = 0.5 + view.covers.yz * reach * toward.xy / max(aside, 1e-9);
        at = clamp(at, margin, 1.0 - margin);
        beyond = at;
        outside = reach - 1.0;
    } else {
        let level = length(toward.xz);
        // Straight up or down, any longitude will do. `atan2` of nothing and
        // nothing isn't a number everywhere.
        let ahead = select(1.0, toward.z, level > 1e-6);
        let aside = select(0.0, toward.x, level > 1e-6);
        let whole = vec2<f32>(atan2(aside, ahead) * 0.5, atan2(toward.y, level)) / M_PI_F + 0.5;
        at = (whole - view.covers.xy) / view.covers.zw;
        var past = max(-at, at - 1.0);
        if (view.covers.z >= 1.0) {
            let edge = min(at.x, 1.0 - at.x);
            mixed = 0.5 * saturate(1.0 - edge / margin.x);
            past.x = -1.0;
        }
        if (view.covers.w >= 1.0) {
            past.y = -1.0;
        }
        outside = max(past.x, past.y);
        beyond = clamp(vec2<f32>(select(0.0, 1.0, at.x < 0.5), at.y), margin, 1.0 - margin);
        at = clamp(at, margin, 1.0 - margin);
    }
    let shown = saturate(0.5 - outside / max(fwidth(outside), 1e-6));
    return SphereSample(at, beyond, mixed, shown);
}

// Plays: where a fragment at `unit` of `content`, a view into a sphere,
// samples its picture, `size` texels big.
fn sphere_content(unit: vec2<f32>, content: Content, size: vec2<f32>) -> SphereSample {
    let texels = vec2<f32>(length(content.part.across * size), length(content.part.down * size));
    var sample = sphere_sample(unit, content.sphere, texels);
    sample.position = content_position(sample.position, content.part);
    sample.beyond = content_position(sample.beyond, content.part);
    return sample;
}

// Plays: where a fragment at `position` samples a texture `size` big: there,
// or, for a view into a sphere, where that finds it. Call it where the
// fragment's flow is still uniform.
fn content_sample(position: vec2<f32>, content: Content, size: vec2<f32>, upscaling: u32) -> SphereSample {
    var sample = SphereSample(position, position, 0.0, 1.0);
    if (content.sphere.mapping != 0u) {
        sample = sphere_content(position, content, size);
    }
    sample.position = upscaled_position(sample.position, size, fwidth(sample.position), upscaling);
    return sample;
}

// Plays: what an image that covers a sphere shows at `tile_position`, where
// it would sample its atlas drawn as it is: its view, over black.
fn sphere_sprite(sprite: PolychromeSprite, tile_position: vec2<f32>) -> vec4<f32> {
    let content = b_spheres[sprite.sphere - 1u];
    let atlas = vec2<f32>(textureDimensions(t_sprite, 0));
    let origin = vec2<f32>(sprite.tile.bounds.origin);
    let size = vec2<f32>(sprite.tile.bounds.size);
    let at = sphere_content((tile_position * atlas - origin) / size, content, size);
    let position = (origin + at.position * size) / atlas;
    let upscaled = upscaled_position(position, atlas, fwidth(position), sprite.upscaling);
    let color = mix(textureSampleLevel(t_sprite, s_sprite, upscaled, 0.0),
        textureSampleLevel(t_sprite, s_sprite, (origin + at.beyond * size) / atlas, 0.0), at.mixed);
    return mix(vec4<f32>(0.0, 0.0, 0.0, 1.0), color, at.shown);
}
