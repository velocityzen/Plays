// Plays: a sprite's corner, at `position` in device pixels, drawn through
// `projection`, numbered from 1, if it isn't 0 (see `Projection`): where
// it shows in clip space, as far off as it is, so what's sampled across
// the sprite is in perspective; and how far inside each edge of
// `clip_bounds` it shows.
Projected project(float2 position, uint projection,
                  constant ProjectionMatrix *projections,
                  Bounds_ScaledPixels clip_bounds,
                  constant Size_DevicePixels *viewport_size) {
  float w = 1.0;
  if (projection != 0) {
    ProjectionMatrix matrix = projections[projection - 1];
    float3 at = float3(position, 1.0);
    float3 across = float3(matrix.rows[0][0], matrix.rows[0][1], matrix.rows[0][2]);
    float3 down = float3(matrix.rows[1][0], matrix.rows[1][1], matrix.rows[1][2]);
    float3 far = float3(matrix.rows[2][0], matrix.rows[2][1], matrix.rows[2][2]);
    w = max(dot(far, at), matrix.least);
    position = float2(dot(across, at), dot(down, at)) / w;
  }
  float2 viewport = float2((float)viewport_size->width,
                           (float)viewport_size->height);
  float2 shown = position / viewport * float2(2., -2.) + float2(-1., 1.);
  float4 distance = float4(position.x - clip_bounds.origin.x,
                           clip_bounds.origin.x + clip_bounds.size.width - position.x,
                           position.y - clip_bounds.origin.y,
                           clip_bounds.origin.y + clip_bounds.size.height - position.y);
  return Projected{float4(shown * w, 0., w), distance};
}
