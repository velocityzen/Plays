// Plays: ProRes RAW, developed from its Bayer mosaic (red's sample at its
// top left) as Plays' src/media/raw.rs develops it on the CPU. Matches
// `RAW_PARAMS_SIZE` in metal_renderer.rs; Plays packs it.
struct RawParams {
  // Rows from the camera's RGB, each a part of white, to BT.2020's linear
  // light, a part of PQ's peak.
  float4 matrix[3];
  // Red's, green's and blue's scale from a code above black to a part of
  // white, white balanced; black's code last.
  float4 scales;
  // Each color's sensor white, white balanced, as a part of white; last,
  // the brightest light the camera gets, a part of PQ's peak.
  float4 clips;
  // The picture's left, top, width and height in the mosaic.
  uint4 window;
  // The mosaic's width and height, then the frame's id, low word first,
  // which it's developed once by, however often it's drawn.
  uint4 mosaic;
};

// A color at this part of its sensor white or past it is taken as clipped.
constant float RAW_CLIPPED = 0.99;

// The sample at `at`, mirrored into the mosaic about its first and last row
// and column, a part of white, white balanced, up to its color's sensor
// white.
float raw_sample(texture2d<float> mosaic, int2 at, constant RawParams *raw) {
  int2 last = int2(raw->mosaic.xy) - 1;
  at = clamp(last - abs(last - abs(at)), int2(0), last);
  float code = mosaic.read(uint2(at)).r * 65535.0;
  int color = (at.x & 1) + (at.y & 1);
  return clamp((code - raw->scales.w) * raw->scales[color], 0.0, raw->clips[color]);
}

// The camera's RGB at a pixel of `site` (0 red, 1 green by red, 2 green by
// blue, 3 blue) by Malvar, He and Cutler's linear filters (2004), from the
// 13 samples of its 5x5 they read: its own, those to its left, right, up
// and down, those two away, then its corners.
float3 raw_demosaic(thread const float *v, int site) {
  float own = v[0];
  float corners = v[9] + v[10] + v[11] + v[12];
  float far = v[5] + v[6] + v[7] + v[8];
  float green = (4.0 * own + 2.0 * (v[1] + v[2] + v[3] + v[4]) - far) / 8.0;
  float across = (6.0 * own + 2.0 * corners - 1.5 * far) / 8.0;
  float along_row =
      (5.0 * own + 4.0 * (v[1] + v[2]) - (v[5] + v[6]) - corners + 0.5 * (v[7] + v[8])) / 8.0;
  float along_column =
      (5.0 * own + 4.0 * (v[3] + v[4]) - (v[7] + v[8]) - corners + 0.5 * (v[5] + v[6])) / 8.0;
  switch (site) {
  case 0:
    return float3(own, green, across);
  case 1:
    return float3(along_row, own, along_column);
  case 2:
    return float3(along_column, own, along_row);
  default:
    return float3(across, green, own);
  }
}

// `color`, white at most, with `hue`'s hue: as bright, and as colorful as
// it is or as keeps it between none and white; grey where `hue` has none.
float3 raw_with_hue(float3 color, float3 hue) {
  float bright = (color.r + color.g + color.b) / 3.0;
  float3 direction = hue - (hue.r + hue.g + hue.b) / 3.0;
  // Rounding its mean leaves it a little along grey, which isn't a hue: a
  // grey's, magnified, would make it brighter or darker.
  direction -= (direction.r + direction.g + direction.b) / 3.0;
  float along = length(direction);
  // Within what rounding its mean can leave, it's grey.
  float most = max(max(abs(hue.r), abs(hue.g)), abs(hue.b));
  if (along <= 4.0 * 1.1920929e-7 * most) {
    return float3(bright);
  }
  float colorful = length(color - bright) / along;
  for (int c = 0; c < 3; c++) {
    float d = direction[c];
    float room = d > 0.0 ? 1.0 - bright : bright;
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
float3 raw_camera(texture2d<float> mosaic, int2 at, constant RawParams *raw) {
  const int2 taps[13] = {int2(0, 0),   int2(-1, 0), int2(1, 0),  int2(0, -1), int2(0, 1),
                         int2(-2, 0),  int2(2, 0),  int2(0, -2), int2(0, 2),  int2(-1, -1),
                         int2(1, -1),  int2(-1, 1), int2(1, 1)};
  float v[13];
  float most = 0.0;
  for (int k = 0; k < 13; k++) {
    v[k] = raw_sample(mosaic, at + taps[k], raw);
    most = max(most, v[k]);
  }
  int site = (at.y & 1) * 2 + (at.x & 1);
  float3 camera = raw_demosaic(v, site);
  if (most <= 1.0) {
    return camera;
  }
  for (int k = 0; k < 13; k++) {
    v[k] = min(v[k], 1.0);
  }
  float3 clipped = raw_demosaic(v, site);
  float brightest = max(camera.r, max(camera.g, camera.b));
  float3 hue = select(camera, float3(brightest), camera >= RAW_CLIPPED * raw->clips.rgb);
  return raw_with_hue(clipped, hue);
}

// Linear light relative to SDR white at pixel `pixel` of the picture: none
// below none, none past the camera's peak.
float3 raw_light(texture2d<float> mosaic, int2 pixel, constant RawParams *raw) {
  float3 camera = raw_camera(mosaic, int2(raw->window.xy) + pixel, raw);
  float3 light = float3(dot(raw->matrix[0].xyz, camera), dot(raw->matrix[1].xyz, camera),
                        dot(raw->matrix[2].xyz, camera));
  return clamp(light, 0.0, raw->clips.w) * (PQ_PEAK_NITS / REFERENCE_WHITE_NITS);
}

// Plays: ProRes RAW's mosaic developed into its picture's linear light,
// relative to SDR white, a pixel a thread: once a frame, however often it's
// drawn.
kernel void raw_develop(texture2d<float> mosaic [[texture(0)]],
                        texture2d<half, access::write> developed [[texture(1)]],
                        constant RawParams *raw [[buffer(0)]],
                        uint2 pixel [[thread_position_in_grid]]) {
  if (pixel.x >= raw->window.z || pixel.y >= raw->window.w) {
    return;
  }
  developed.write(half4(half3(raw_light(mosaic, int2(pixel), raw)), 1.0h), pixel);
}

// Plays: ProRes RAW's picture, developed by `raw_develop`, mixed as a
// texture's linear filter mixes it and tone mapped as other HDR video.
fragment float4 surface_raw_fragment(
    SurfaceFragmentInput input [[stage_in]],
    texture2d<float> developed [[texture(SurfaceInputIndex_YTexture)]],
    texture2d<float> gamut [[texture(SurfaceInputIndex_GamutTexture)]],
    constant HdrSurfaceParams *params [[buffer(SurfaceInputIndex_HdrParams)]],
    constant float &gamma [[buffer(SurfaceInputIndex_Gamma)]],
    constant uint &upscaling [[buffer(SurfaceInputIndex_Upscaling)]],
    constant Content &content [[buffer(SurfaceInputIndex_Content)]]) {
  constexpr sampler linear_clamp(filter::linear, address::clamp_to_edge);
  SphereSample at = content_sample(input.texture_position, content, developed, upscaling);
  float3 light = mix(developed.sample(linear_clamp, at.position).rgb,
                     developed.sample(linear_clamp, at.beyond).rgb, at.mixed);
  return float4(hdr_output(light, params, gamma, float2(0.0), gamut).rgb * at.shown, 1.0);
}
