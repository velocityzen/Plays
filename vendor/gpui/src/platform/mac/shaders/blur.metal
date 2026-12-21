// Plays: blurs (see `BlurLayer` in scene.rs). What's in one is drawn
// alone, blurred by `blur_pass_*` a kernel at a time, across then down,
// and laid over what's under it by `blur_lay_*`.

// A kernel's weights, its middle and up to 64 taps each way of it, padded
// to a multiple of four.
constant uint BLUR_PASS_WEIGHTS = 68;

// What a pass makes, in the viewport's pixels: its `region` (left, top,
// right and bottom), nothing past which is read; how far apart its taps
// are, across and down; how many each way of the middle; and their
// weights, from the middle out. As `BlurPassParams` in Rust.
struct BlurPassParams {
  float4 region;
  float2 step;
  uint taps;
  uint pad;
  float weights[BLUR_PASS_WEIGHTS];
};

// Where a blur's laid, in the viewport's pixels (left, top, right and
// bottom), and the clip shape it's laid within. As `BlurLayParams` in
// Rust.
struct BlurLayParams {
  float4 region;
  uint clip_shape;
  uint pad[3];
};

struct BlurVertexOutput {
  float4 position [[position]];
};

// A corner of `region`, in the viewport's pixels, in clip space.
BlurVertexOutput blur_region_vertex(float2 unit_vertex, float4 region,
                                    constant Size_DevicePixels *viewport_size) {
  float2 size = float2(viewport_size->width, viewport_size->height);
  float2 position = mix(region.xy, region.zw, unit_vertex);
  return BlurVertexOutput{
      float4(position / size * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0)};
}

vertex BlurVertexOutput blur_pass_vertex(
    uint unit_vertex_id [[vertex_id]],
    constant float2 *unit_vertices [[buffer(BlurPassInputIndex_Vertices)]],
    constant BlurPassParams *params [[buffer(BlurPassInputIndex_Params)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(BlurPassInputIndex_ViewportSize)]]) {
  return blur_region_vertex(unit_vertices[unit_vertex_id], params->region,
                            viewport_size);
}

// Each tap's texel times its weight, none past the region.
fragment float4 blur_pass_fragment(
    BlurVertexOutput input [[stage_in]],
    constant BlurPassParams *params [[buffer(BlurPassInputIndex_Params)]],
    texture2d<float> source [[texture(BlurPassInputIndex_Source)]]) {
  float2 pixel = floor(input.position.xy);
  int taps = int(params->taps);
  float4 sum = float4(0.0);
  for (int i = -taps; i <= taps; i++) {
    float2 at = pixel + params->step * float(i);
    if (all(at >= params->region.xy) && all(at < params->region.zw)) {
      sum += source.read(uint2(at)) * params->weights[abs(i)];
    }
  }
  return sum;
}

vertex BlurVertexOutput blur_lay_vertex(
    uint unit_vertex_id [[vertex_id]],
    constant float2 *unit_vertices [[buffer(BlurLayInputIndex_Vertices)]],
    constant BlurLayParams *params [[buffer(BlurLayInputIndex_Params)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(BlurLayInputIndex_ViewportSize)]]) {
  return blur_region_vertex(unit_vertices[unit_vertex_id], params->region,
                            viewport_size);
}

// What's blurred, premultiplied, as much as its clip shape shows it. What's
// drawn over what's drawn in it adds up its alpha, so past all of it.
fragment float4 blur_lay_fragment(
    BlurVertexOutput input [[stage_in]],
    constant BlurLayParams *params [[buffer(BlurLayInputIndex_Params)]],
    texture2d<float> blurred [[texture(BlurLayInputIndex_Source)]],
    constant ClipShape *clip_shapes [[buffer(BlurLayInputIndex_ClipShapes)]],
    constant ClipEdge *clip_edges [[buffer(BlurLayInputIndex_ClipEdges)]],
    constant uint *clip_bands [[buffer(BlurLayInputIndex_ClipBands)]]) {
  float4 color = blurred.read(uint2(input.position.xy));
  float shown = clip_shape_alpha(input.position.xy, params->clip_shape,
                                 clip_shapes, clip_edges, clip_bands);
  return float4(color.rgb, min(color.a, 1.0)) * shown;
}

// Plays: `color`, unmultiplied, premultiplied.
float4 premultiplied(float4 color) {
  return float4(color.rgb * color.a, color.a);
}

// Plays: shapes (see `BlurLayer` and `Grown` in scene.rs). What's in one is
// drawn alone, each pixel the most of what's drawn over it, premultiplied,
// grown by `grow_pass_*` an ellipse at a time, cut out by what's drawn over
// it then, which takes away as much of it as it covers, and blurred and
// laid over what's under it as a blur is.

// What a pass grows, in the viewport's pixels: its `region` (left, top,
// right and bottom), nothing past which is read, and how far it grows it
// across and down. As `GrowPassParams` in Rust.
struct GrowPassParams {
  float4 region;
  float2 grown;
  float2 pad;
};

vertex BlurVertexOutput grow_pass_vertex(
    uint unit_vertex_id [[vertex_id]],
    constant float2 *unit_vertices [[buffer(BlurPassInputIndex_Vertices)]],
    constant GrowPassParams *params [[buffer(BlurPassInputIndex_Params)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(BlurPassInputIndex_ViewportSize)]]) {
  return blur_region_vertex(unit_vertices[unit_vertex_id], params->region,
                            viewport_size);
}

// The most of what's within an ellipse `grown` wide across and down of each
// pixel, none past the region, as Plays' raster grows shapes: of each row
// it reaches, all of it within it, and the pixels just past it as far as it
// reaches them; of a row past its top or bottom, as much as it reaches it.
// Of what's as much, the first.
fragment float4 grow_pass_fragment(
    BlurVertexOutput input [[stage_in]],
    constant GrowPassParams *params [[buffer(BlurPassInputIndex_Params)]],
    texture2d<float> source [[texture(BlurPassInputIndex_Source)]]) {
  float2 pixel = floor(input.position.xy);
  float4 region = params->region;
  float across = params->grown.x;
  float down = params->grown.y;
  float4 most = float4(0.0);
  int rows = int(ceil(down));
  for (int row = 0; row <= rows && most.a < 1.0; row++) {
    float half_width = 0.0;
    float weight = 1.0;
    if (float(row) <= down) {
      float tall = down > 0.0 ? float(row) / down : 0.0;
      half_width = across * sqrt(max(1.0 - tall * tall, 0.0));
    } else {
      weight = max(down + 1.0 - float(row), 0.0);
    }
    if (weight <= 0.0) {
      continue;
    }
    float whole = floor(half_width);
    float part = half_width - whole;
    int reach = int(whole) + (part > 0.0 ? 1 : 0);
    for (int side = -1; side <= 1; side += 2) {
      float y = pixel.y + float(side * row);
      if ((row == 0 && side > 0) || y < region.y || y >= region.w) {
        continue;
      }
      for (int i = -reach; i <= reach; i++) {
        float x = pixel.x + float(i);
        if (x < region.x || x >= region.z) {
          continue;
        }
        float scale = weight * (float(abs(i)) > whole ? part : 1.0);
        float4 texel = source.read(uint2(uint(x), uint(y))) * scale;
        if (texel.a > most.a) {
          most = texel;
        }
      }
    }
  }
  return most;
}
