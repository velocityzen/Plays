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

fragment float4 visualizer_fragment(
    VisualizerFragmentInput input [[stage_in]],
    constant Visualizer *visualizers
    [[buffer(VisualizerInputIndex_Visualizers)]]) {
  Visualizer visualizer = visualizers[input.visualizer_id];
  float coverage;
  switch (visualizer.kind) {
  case VisualizerKind_Speaker:
  default:
    coverage = speaker(input.position.xy, visualizer.bounds,
                       visualizer.params[0], visualizer.params[1]);
    break;
  }
  return float4(input.color.rgb, input.color.a * coverage);
}
