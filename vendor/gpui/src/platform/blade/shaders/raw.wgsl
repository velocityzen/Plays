// --- ProRes RAW --- //
// Plays: its mosaic developed as it's drawn, as `shaders/raw.metal`'s
// `surface_raw_fragment` and Plays' src/media/raw.rs develop it: above the
// sensor's black, white balanced and clipped at each color's sensor white,
// demosaiced by Malvar, He and Cutler's filters, a highlight past white
// rebuilt with its hue, then to BT.2020's light, none past the camera's
// peak. Its samples are 16 bits, two bytes of a texel each.

// A color at this part of its sensor's white the sensor clipped.
const RAW_CLIPPED: f32 = 0.99;

// The sample at `at`, mirrored into the mosaic about its first and last row
// and column, which keeps each color: a part of white, white balanced, up
// to its color's sensor white.
fn raw_sample(at: vec2<i32>) -> f32 {
    let last = vec2<i32>(yuv_params.raw_mosaic.xy) - vec2<i32>(1);
    let inside = clamp(last - abs(last - abs(at)), vec2<i32>(0), last);
    let bytes = textureLoad(t_yuv_y, inside, 0);
    let code = round(bytes.g * 255.0) * 256.0 + round(bytes.r * 255.0);
    let color = (inside.x & 1) + (inside.y & 1);
    let part = (code - yuv_params.raw_scales.w) * yuv_params.raw_scales[color];
    return clamp(part, 0.0, yuv_params.raw_clips[color]);
}

// The camera's RGB at a pixel of `site` (0 red, 1 green by red, 2 green by
// blue, 3 blue) by Malvar, He and Cutler's linear filters (2004), from the
// 13 samples of its 5x5 they read: its own, those to its left, right, up
// and down, those two away, then its corners.
fn raw_demosaic(v: array<f32, 13>, site: i32) -> vec3<f32> {
    let own = v[0];
    let corners = v[9] + v[10] + v[11] + v[12];
    let far = v[5] + v[6] + v[7] + v[8];
    let green = (4.0 * own + 2.0 * (v[1] + v[2] + v[3] + v[4]) - far) / 8.0;
    let across = (6.0 * own + 2.0 * corners - 1.5 * far) / 8.0;
    let along_row = (5.0 * own + 4.0 * (v[1] + v[2]) - (v[5] + v[6]) - corners + 0.5 * (v[7] + v[8])) / 8.0;
    let along_column = (5.0 * own + 4.0 * (v[3] + v[4]) - (v[7] + v[8]) - corners + 0.5 * (v[5] + v[6])) / 8.0;
    switch (site) {
        case 0: {
            return vec3<f32>(own, green, across);
        }
        case 1: {
            return vec3<f32>(along_row, own, along_column);
        }
        case 2: {
            return vec3<f32>(along_column, own, along_row);
        }
        default: {
            return vec3<f32>(across, green, own);
        }
    }
}

// `color`, white at most, with `hue`'s hue: as bright, and as colorful as
// it is or as keeps it between none and white; grey where `hue` has none.
fn raw_with_hue(color: vec3<f32>, hue: vec3<f32>) -> vec3<f32> {
    let bright = (color.r + color.g + color.b) / 3.0;
    var direction = hue - (hue.r + hue.g + hue.b) / 3.0;
    // Rounding its mean leaves it a little along grey, which isn't a hue: a
    // grey's, magnified, would make it brighter or darker.
    direction -= (direction.r + direction.g + direction.b) / 3.0;
    let along = length(direction);
    // Within what rounding its mean can leave, it's grey.
    let most = max(max(abs(hue.r), abs(hue.g)), abs(hue.b));
    if (along <= 4.0 * 1.1920929e-7 * most) {
        return vec3<f32>(bright);
    }
    var colorful = length(color - bright) / along;
    for (var c = 0; c < 3; c++) {
        let d = direction[c];
        let room = select(bright, 1.0 - bright, d > 0.0);
        if (abs(d) * colorful > room) {
            colorful = room / abs(d);
        }
    }
    return bright + direction * colorful;
}

// The camera's RGB at `at` in the mosaic. Where a sample it reads is past
// white, as bright and as colorful as the samples clipped at white make
// it, with the hue of the samples as they are, a color the sensor clipped
// taken as its brightest.
fn raw_camera(at: vec2<i32>) -> vec3<f32> {
    var taps = array<vec2<i32>, 13>(
        vec2<i32>(0, 0), vec2<i32>(-1, 0), vec2<i32>(1, 0), vec2<i32>(0, -1), vec2<i32>(0, 1),
        vec2<i32>(-2, 0), vec2<i32>(2, 0), vec2<i32>(0, -2), vec2<i32>(0, 2),
        vec2<i32>(-1, -1), vec2<i32>(1, -1), vec2<i32>(-1, 1), vec2<i32>(1, 1));
    var v: array<f32, 13>;
    var most = 0.0;
    for (var k = 0; k < 13; k++) {
        v[k] = raw_sample(at + taps[k]);
        most = max(most, v[k]);
    }
    let site = (at.y & 1) * 2 + (at.x & 1);
    let camera = raw_demosaic(v, site);
    if (most <= 1.0) {
        return camera;
    }
    for (var k = 0; k < 13; k++) {
        v[k] = min(v[k], 1.0);
    }
    let clipped = raw_demosaic(v, site);
    let brightest = max(camera.r, max(camera.g, camera.b));
    let hue = select(camera, vec3<f32>(brightest), camera >= RAW_CLIPPED * yuv_params.raw_clips.rgb);
    return raw_with_hue(clipped, hue);
}

// Linear light relative to SDR white at pixel `pixel` of the picture: none
// below none, none past the camera's peak.
fn raw_light(pixel: vec2<i32>) -> vec3<f32> {
    let camera = raw_camera(vec2<i32>(yuv_params.raw_window.xy) + pixel);
    let m = yuv_params.raw_matrix;
    let light = vec3<f32>(dot(m[0].xyz, camera), dot(m[1].xyz, camera), dot(m[2].xyz, camera));
    let peak = vec3<f32>(yuv_params.raw_clips.w);
    return clamp(light, vec3<f32>(0.0), peak) * (PQ_PEAK_NITS / REFERENCE_WHITE_NITS);
}

// Plays: the whole of a mosaic's picture, to develop it into, a pixel a
// fragment.
@vertex
fn vs_raw_develop(@builtin(vertex_index) vertex_id: u32) -> @builtin(position) vec4<f32> {
    let corner = vec2<f32>(f32(vertex_id & 1u), f32(vertex_id >> 1u)) * 4.0 - 1.0;
    return vec4<f32>(corner, 0.0, 1.0);
}

// Plays: ProRes RAW's mosaic developed into its picture's linear light,
// relative to SDR white: once a frame, however often it's drawn.
@fragment
fn fs_raw_develop(@builtin(position) position: vec4<f32>) -> @location(0) vec4<f32> {
    return vec4<f32>(raw_light(vec2<i32>(position.xy)), 1.0);
}

// Plays: ProRes RAW's picture, developed by `fs_raw_develop` (`t_yuv_cb`),
// mixed as a texture's linear filter mixes it and fitted as other HDR
// video.
@fragment
fn fs_yuv_raw(input: YuvVarying) -> @location(0) vec4<f32> {
    let at = content_sample(input.texture_position, yuv_params.content,
        vec2<f32>(textureDimensions(t_yuv_cb, 0)), yuv_params.upscaling);
    if (any(input.clip_distances < vec4<f32>(0.0))) {
        return vec4<f32>(0.0);
    }
    let light = mix(textureSampleLevel(t_yuv_cb, s_yuv, at.position, 0.0).rgb,
        textureSampleLevel(t_yuv_cb, s_yuv, at.beyond, 0.0).rgb, at.mixed);
    let encoded = yuv_hdr_encoded(light, vec2<f32>(0.0)) * at.shown;
    let shown = yuv_dithered(yuv_apply_gamma(encoded, yuv_params.gamma), input.position.xy);
    return blend_color(vec4<f32>(shown, 1.0), window_shown(input.position.xy));
}
