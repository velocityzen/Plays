// Plays: visualizers, each a quad drawn by a shader of its own, which its
// `kind` names (see `Visualizer` and PLAYS.md).

struct VisualizerVertexOutput {
  float4 position [[position]];
  float4 color [[flat]];
  uint visualizer_id [[flat]];
  float clip_distance [[clip_distance]][4];
};

struct VisualizerFragmentInput {
  float4 position [[position]];
  float4 color [[flat]];
  uint visualizer_id [[flat]];
};

vertex VisualizerVertexOutput visualizer_vertex(
    uint unit_vertex_id [[vertex_id]], uint visualizer_id [[instance_id]],
    constant float2 *unit_vertices [[buffer(VisualizerInputIndex_Vertices)]],
    constant Visualizer *visualizers
    [[buffer(VisualizerInputIndex_Visualizers)]],
    constant Size_DevicePixels *viewport_size
    [[buffer(VisualizerInputIndex_ViewportSize)]]) {
  float2 unit_vertex = unit_vertices[unit_vertex_id];
  Visualizer visualizer = visualizers[visualizer_id];
  float4 device_position =
      to_device_position(unit_vertex, visualizer.bounds, viewport_size);
  float4 clip_distance = distance_from_clip_rect(
      unit_vertex, visualizer.bounds, visualizer.content_mask.bounds);
  return VisualizerVertexOutput{
      device_position,
      hsla_to_rgba(visualizer.color),
      visualizer_id,
      {clip_distance.x, clip_distance.y, clip_distance.z, clip_distance.w}};
}

// How much of the pixel `distance` from the middle a ring of `radius`
// covers: `width` wide, its edges blurred over `blur` either side.
float ring(float distance, float radius, float width, float blur) {
  float x = distance - radius;
  return smoothstep(-blur, blur, x + width / 2.) -
         smoothstep(-blur, blur, x - width / 2.);
}

// A speaker seen from the front, in the middle of `bounds`, as wide as
// fits: two thin rings, blurred over a point (`scale` device pixels),
// which move out with `level`, from 0 to 1 (as `VisualizerShader::encode`
// clamps it): its basket's rim, a point wide, and inside it its cone's
// edge, two points wide, which moves twice as far. How much of the pixel
// at `position` it covers.
float speaker(float2 position, Bounds_ScaledPixels bounds, float level,
              float scale) {
  float2 size = float2(bounds.size.width, bounds.size.height);
  float2 center = float2(bounds.origin.x, bounds.origin.y) + size / 2.;
  float radius = max(0.46 * min(size.x, size.y), 1.);
  float distance = length(position - center);
  float blur = max(scale, 0.5);
  float rim = ring(distance, (0.96 + 0.04 * level) * radius, scale, blur);
  float cone =
      ring(distance, (0.84 + 0.08 * level) * radius, 2. * scale, blur);
  return max(rim, cone);
}

// The line and the glow of a wave over `visualizer`'s bounds (see
// `VisualizerShader::Wave`), half in `core`: the color at `position`, and
// how much of the pixel it covers.
float4 wave(float2 position, constant Visualizer &visualizer, float4 core) {
  float2 origin =
      float2(visualizer.bounds.origin.x, visualizer.bounds.origin.y);
  float2 size =
      float2(visualizer.bounds.size.width, visualizer.bounds.size.height);
  float fill = visualizer.params[0];
  float scale = visualizer.params[1];
  float rest = visualizer.params[2] * scale;
  float headroom = visualizer.params[3] * scale;
  float across = clamp((position.x - origin.x) / max(size.x, 1.), 0., 1.);

  // A cubic B-spline through the heights, and how steep it is there.
  float along = across * 31.;
  int at = min(int(along), 30);
  float t = along - float(at);
  float a = visualizer.heights[max(at - 1, 0)];
  float b = visualizer.heights[at];
  float c = visualizer.heights[at + 1];
  float d = visualizer.heights[min(at + 2, 31)];
  float s = 1. - t;
  float height = (s * s * s * a + (3. * t * t * t - 6. * t * t + 4.) * b +
                  (3. * s * s * s - 6. * s * s + 4.) * c + t * t * t * d) /
                 6.;
  float slope = (-s * s * a + (3. * t * t - 4. * t) * b +
                 (4. * s - 3. * s * s) * c + t * t * d) /
                2.;

  // How far below the line the pixel is, in points, straight down, and from
  // the nearest of it: where it's steep that's nearer, but the further away,
  // the less that says.
  float rise = max(size.y - rest - headroom, 0.);
  float line = origin.y + size.y - rest - rise * height;
  float steep = slope * rise * 31. / max(size.x, 1.);
  float below = (position.y - line) / scale;
  float near = abs(below) / sqrt(1. + steep * steep);
  float leaning = steep / (1. + abs(below) / 6.);
  float away = abs(below) / sqrt(1. + leaning * leaning);

  float covered = 1. - smoothstep(0.6, 1.6, near);
  float halo = (0.35 + 0.4 * height) * exp(-away / 7.) +
               (0.1 + 0.25 * height) * exp(-away / 26.);
  // It's gone at the top of the bounds, however high the line is.
  halo *= smoothstep(0., max(headroom, 1.), position.y - origin.y);
  float room = max((origin.y + size.y - line) / scale, 1.);
  float under = below > 0. ? fill * pow(max(1. - below / room, 0.), 1.5) : 0.;

  float stop = across * 3.;
  int from = min(int(stop), 2);
  Rgba left = visualizer.colors[from];
  Rgba right = visualizer.colors[from + 1];
  float3 glow = mix(float3(left.r, left.g, left.b),
                    float3(right.r, right.g, right.b),
                    smoothstep(0., 1., stop - float(from)));
  return float4(mix(glow, core.rgb, 0.5 * covered),
                1. - (1. - covered) * (1. - min(halo, 1.)) * (1. - under));
}

fragment float4 visualizer_fragment(
    VisualizerFragmentInput input [[stage_in]],
    constant Visualizer *visualizers
    [[buffer(VisualizerInputIndex_Visualizers)]]) {
  constant Visualizer &visualizer = visualizers[input.visualizer_id];
  float coverage;
  switch (visualizer.kind) {
  case VisualizerKind_Wave: {
    float4 drawn = wave(input.position.xy, visualizer, input.color);
    return float4(drawn.rgb, input.color.a * drawn.a);
  }
  case VisualizerKind_Speaker:
  default:
    coverage = speaker(input.position.xy, visualizer.bounds,
                       visualizer.params[0], visualizer.params[1]);
    break;
  }
  return float4(input.color.rgb, input.color.a * coverage);
}
