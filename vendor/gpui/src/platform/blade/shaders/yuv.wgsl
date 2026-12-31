// --- Plays: video frames' planes, converted as they are drawn (see PLAYS.md) --- //

// Matches YuvParams in blade_renderer/yuv.rs.
struct YuvParams {
    bounds: Bounds,
    content_mask: Bounds,
    // ContentTransform's origin and across, then its down.
    content_origin_across: vec4<f32>,
    content_down: vec4<f32>,
    // Columns from samples (y, cb, cr, 1) to nonlinear R'G'B'.
    ycbcr_to_rgb: mat4x4<f32>,
    // Columns from the video's linear RGB to sRGB's.
    to_srgb_primaries: mat4x4<f32>,
    // 0 for SDR, 1 for PQ, 2 for HLG.
    transfer: u32,
    gamma: f32,
    // Whether Cb and Cr are planes of their own, rather than one.
    planar: u32,
    // Whether samples are 16 bits, two bytes of a texel each.
    wide: u32,
    // Where the first Cb and Cr samples sit, in luma samples from the
    // top-left corner (xy).
    chroma_siting: vec4<f32>,
    // The brightest the video gets, in nits; 0 when it isn't known.
    peak_nits: f32,
    // How it's scaled up, as `upscaled_position` numbers it.
    upscaling: u32,
    // SDR white in nits where the shot's colors are squeezed into BT.709's
    // gamut, by the table `t_yuv_gamut` holds; 0 where they aren't.
    gamut_white: f32,
    // The step between two values of what's drawn into, where it has fewer
    // than the video's colors need: 1/255 for 8 bits. 0 otherwise.
    step: f32,
    // HDR10+'s curve for the scene fitted under SDR white, as hdr's
    // SceneCurve::params: its degree, 0 without one; the scene's
    // peak relative to SDR white; its knee's x and y; then its control
    // points after black, the last 1.
    scene_curve: array<vec4<f32>, 5>,
    // Dolby Vision's curve for the shot fitted to SDR white, as hdr's
    // ShotFit::params: 1 or 2 by its curve, 0 without one, then its parts.
    shot_curve: array<vec4<f32>, 8>,
    // Plays' curve fitted to SDR white, which tone maps by neither, as
    // hdr's ToneCurve::params: 1 for Reinhard's, then its knee; 2
    // for BT.2390's, then its parameters; 3 for ST 2094-10's, then the
    // rest of a shot's.
    tone_curve: array<vec4<f32>, 8>,
    // How a mosaic develops, as Plays' raw::Development, zeros for other
    // frames: the rows of the matrix from the camera's RGB to BT.2020's
    // light, a part of PQ's peak; red's, green's and blue's scales, then
    // the sensor's black, as a 16-bit sample; their clips, then the
    // brightest light; the picture's left, top, width and height in the
    // mosaic; the mosaic's width and height.
    raw_matrix: array<vec4<f32>, 3>,
    raw_scales: vec4<f32>,
    raw_clips: vec4<f32>,
    raw_window: vec4<u32>,
    raw_mosaic: vec4<u32>,
    // The part of its frames the shot's picture fills, as hdr's
    // ShotFit::picture, which tone detail is held within.
    picture: vec4<f32>,
    // What of the frame shows, for the fragment shader to find it by.
    content: Content,
}

var<uniform> yuv_params: YuvParams;
var t_yuv_y: texture_2d<f32>;
var t_yuv_cb: texture_2d<f32>;
var t_yuv_cr: texture_2d<f32>;
var s_yuv: sampler;
// Plays: tone detail's blur at the video's size (`fs_yuv_detail_down`), or
// the differences or their blur across it while those are blurred; none,
// and none kept, where the shot keeps none.
var t_yuv_detail: texture_2d<f32>;
// Plays: the table a Dolby Vision shot's colors are squeezed into BT.709's
// gamut by (the prelude's `gamut_squeezed`), where `gamut_white` isn't 0.
var t_yuv_gamut: texture_2d<f32>;

struct YuvVarying {
    @builtin(position) position: vec4<f32>,
    @location(0) texture_position: vec2<f32>,
    @location(3) clip_distances: vec4<f32>,
}

@vertex
fn vs_yuv(@builtin(vertex_index) vertex_id: u32) -> YuvVarying {
    let unit_vertex = vec2<f32>(f32(vertex_id & 1u), 0.5 * f32(vertex_id & 2u));
    let content = ContentTransform(
        yuv_params.content_origin_across.xy,
        yuv_params.content_origin_across.zw,
        yuv_params.content_down.xy,
    );
    var out = YuvVarying();
    out.position = to_device_position(unit_vertex, yuv_params.bounds);
    out.texture_position = content_position(unit_vertex, content);
    out.clip_distances = distance_from_clip_rect(unit_vertex, yuv_params.bounds, yuv_params.content_mask);
    return out;
}

// A little-endian 16-bit sample from its two bytes, as a fraction of 65535.
fn yuv_wide_sample(bytes: vec2<f32>) -> f32 {
    return (bytes.y * 65280.0 + bytes.x * 255.0) / 65535.0;
}

// The 16-bit samples in a texel: one in red and green, a second in blue and
// alpha.
fn yuv_wide_texel(t: texture_2d<f32>, position: vec2<i32>) -> vec2<f32> {
    let bytes = textureLoad(t, position, 0);
    return vec2<f32>(yuv_wide_sample(bytes.rg), yuv_wide_sample(bytes.ba));
}

// Bilinear filtering by hand: filtering the bytes apart would blend high and
// low bytes.
fn yuv_sample_wide(t: texture_2d<f32>, position: vec2<f32>) -> vec2<f32> {
    let size = vec2<i32>(textureDimensions(t, 0));
    let texel = position * vec2<f32>(size) - 0.5;
    let base = floor(texel);
    let f = texel - base;
    let last = size - vec2<i32>(1);
    let p0 = clamp(vec2<i32>(base), vec2<i32>(0), last);
    let p1 = clamp(vec2<i32>(base) + vec2<i32>(1), vec2<i32>(0), last);
    let top = mix(yuv_wide_texel(t, p0), yuv_wide_texel(t, vec2<i32>(p1.x, p0.y)), f.x);
    let bottom = mix(yuv_wide_texel(t, vec2<i32>(p0.x, p1.y)), yuv_wide_texel(t, p1), f.x);
    return mix(top, bottom, f.y);
}

// A plane's samples at `position`: the first, or Cb and Cr interleaved.
fn yuv_sample(t: texture_2d<f32>, position: vec2<f32>) -> vec2<f32> {
    if (yuv_params.wide != 0u) {
        return yuv_sample_wide(t, position);
    }
    return textureSampleLevel(t, s_yuv, position, 0.0).rg;
}

// Where `position` falls in a chroma plane, whose samples sit at
// chroma_siting + 2k in luma samples, rather than at the middle of each
// 2x2 block of them.
fn yuv_chroma_position(position: vec2<f32>, chroma: texture_2d<f32>) -> vec2<f32> {
    let luma = position * vec2<f32>(textureDimensions(t_yuv_y, 0));
    let texel = (luma - yuv_params.chroma_siting.xy) * 0.5 + 0.5;
    return texel / vec2<f32>(textureDimensions(chroma, 0));
}

// Gamma, which bends the encoded signal (Plays' apply_gamma).
fn yuv_apply_gamma(signal: vec3<f32>, gamma: f32) -> vec3<f32> {
    if (gamma == 1.0) {
        return signal;
    }
    return sign(signal) * pow(abs(signal), vec3<f32>(1.0 / gamma));
}

// HDR to an SDR screen by the light and curves of Plays' crates/hdr, whose
// prelude this file is compiled after (blade_renderer.rs); then sRGB's
// curve.
fn yuv_srgb_encode(linear: vec3<f32>) -> vec3<f32> {
    return select(1.055 * pow(linear, vec3<f32>(1.0 / 2.4)) - 0.055, 12.92 * linear, linear <= vec3<f32>(0.0031308));
}

// Plays: `encoded` spread over the values that are drawn into: which of the
// two nearest a pixel gets is decided by its place in a tile of 8 by 8
// (Bayer's ordered dither), so an area comes out right on average, where
// rounding alone would make some of the video's steps twice as large as
// others. A color which is one of those values stays as it is.
fn yuv_dithered(encoded: vec3<f32>, position: vec2<f32>) -> vec3<f32> {
    let at = vec2<u32>(position);
    let t = at.x ^ at.y;
    let rank = ((t & 1u) << 5u) | ((at.y & 1u) << 4u) | ((t & 2u) << 2u)
        | ((at.y & 2u) << 1u) | ((t & 4u) >> 1u) | ((at.y & 4u) >> 2u);
    return encoded + ((f32(rank) + 0.5) / 64.0 - 0.5) * yuv_params.step;
}

@fragment
fn fs_yuv(input: YuvVarying) -> @location(0) vec4<f32> {
    // Plays: scaled up as Plays says, chroma at luma's texel; derivatives
    // before the clip.
    let at = content_sample(input.texture_position, yuv_params.content,
        vec2<f32>(textureDimensions(t_yuv_y, 0)), yuv_params.upscaling);
    if (any(input.clip_distances < vec4<f32>(0.0))) {
        return vec4<f32>(0.0);
    }
    var encoded = yuv_encoded(at.position);
    if (at.mixed > 0.0) {
        encoded = mix(encoded, yuv_encoded(at.beyond), at.mixed);
    }
    encoded *= at.shown;
    let shown = yuv_dithered(yuv_apply_gamma(encoded, yuv_params.gamma), input.position.xy);
    return blend_color(vec4<f32>(shown, 1.0), window_shown(input.position.xy));
}

// What the frame shows at `position`, encoded for an SDR screen, before
// gamma.
fn yuv_encoded(position: vec2<f32>) -> vec3<f32> {
    let signal = yuv_signal(position);
    if (yuv_params.transfer == 0u) {
        return signal;
    }
    let detail = shot_detail_at(t_yuv_detail, s_yuv, position);
    return yuv_hdr_encoded(yuv_hdr_light(signal), detail);
}

// The frame's nonlinear R'G'B' at `position`.
fn yuv_signal(position: vec2<f32>) -> vec3<f32> {
    let y = yuv_sample(t_yuv_y, position).x;
    let chroma = yuv_chroma_position(position, t_yuv_cb);
    var cb_cr: vec2<f32>;
    if (yuv_params.planar != 0u) {
        cb_cr = vec2<f32>(yuv_sample(t_yuv_cb, chroma).x, yuv_sample(t_yuv_cr, chroma).x);
    } else {
        cb_cr = yuv_sample(t_yuv_cb, chroma);
    }
    return saturate((yuv_params.ycbcr_to_rgb * vec4<f32>(y, cb_cr, 1.0)).rgb);
}

// HDR's light for `signal`, relative to SDR white in the video's primaries.
fn yuv_hdr_light(signal: vec3<f32>) -> vec3<f32> {
    if (yuv_params.transfer == 1u) {
        return pq_to_nits(signal) / REFERENCE_WHITE_NITS;
    }
    return hlg_to_nits(signal) / REFERENCE_WHITE_NITS;
}

// HDR's light, relative to SDR white in the video's primaries, in sRGB's
// fitted under SDR white by the video's curves or Plays', with the shot's
// tone detail by `detail` (the prelude's `shot_detail`), its colors
// squeezed into sRGB's gamut, and encoded.
fn yuv_hdr_encoded(light: vec3<f32>, detail: vec2<f32>) -> vec3<f32> {
    let rgb = (yuv_params.to_srgb_primaries * vec4<f32>(light, 0.0)).rgb;
    let fitted = tone_mapped(rgb, 1.0, yuv_params.peak_nits / REFERENCE_WHITE_NITS,
        yuv_params.scene_curve, yuv_params.shot_curve, yuv_params.tone_curve, detail);
    let squeezed = gamut_squeezed(fitted, yuv_params.gamut_white, t_yuv_gamut);
    return yuv_srgb_encode(saturate(squeezed));
}

// Plays: the differences tone detail blurs (the prelude's
// `shot_detail_difference`) at each of an HDR frame's luma samples, drawn
// at its size, which `fs_yuv_detail_across` and `fs_yuv_detail_down` then
// blur, held within its picture (`shot_detail_held`). `vs_raw_develop`
// covers the target.
@fragment
fn fs_yuv_differences(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    let size = vec2<f32>(textureDimensions(t_yuv_y, 0));
    let held = shot_detail_held(position.xy / size, yuv_params.picture, size);
    let light = yuv_hdr_light(yuv_signal(held));
    let rgb = (yuv_params.to_srgb_primaries * vec4<f32>(light, 0.0)).rgb;
    return vec4<f32>(shot_detail_difference(rgb, yuv_params.shot_curve), 0.0, 0.0, 0.0);
}

// Tone detail's differences (`t_yuv_detail`) blurred across.
@fragment
fn fs_yuv_detail_across(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(shot_detail_blurred(t_yuv_detail, vec2<i32>(position.xy), false), 0.0, 0.0, 0.0);
}

// Then down.
@fragment
fn fs_yuv_detail_down(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(shot_detail_blurred(t_yuv_detail, vec2<i32>(position.xy), true), 0.0, 0.0, 0.0);
}
