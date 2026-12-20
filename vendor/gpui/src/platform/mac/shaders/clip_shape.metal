// Plays: how much of the pixel at `position` a clip shape lets show, its
// `shape` numbered from 1 (0 for none, which lets it all show): as much of
// it as the shape's edges cover, or for an inverse one as much as they
// don't. See `ClipShape`.
float clip_shape_alpha(float2 position, uint shape,
                       constant ClipShape *clip_shapes,
                       constant ClipEdge *clip_edges,
                       constant uint *clip_bands) {
  float2 corner = floor(position);
  float shown = 1.0;
  // It and each it's within, out to the outermost, each numbered lower.
  uint at = shape;
  while (at != 0) {
    ClipShape clip = clip_shapes[at - 1];
    float2 origin = float2(clip.bounds.origin.x, clip.bounds.origin.y);
    float2 end = origin + float2(clip.bounds.size.width, clip.bounds.size.height);
    float covered = 0.0;
    if (all(corner + 1.0 > origin) && all(corner < end)) {
      // The edges its band crosses, the others covering none of its row.
      uint band = (uint)(corner.y - floor(origin.y)) / clip.rows;
      uint first = clip_bands[clip.bands + band];
      uint last = clip_bands[clip.bands + band + 1];
      float sum = 0.0;
      for (uint i = first; i < last; i++) {
        sum += clip_edge_right_of(clip_edges[clip_bands[i]], corner.x + 1.0, corner.y);
      }
      covered = min(abs(sum), 1.0);
    }
    shown *= clip.inverse != 0 ? 1.0 - covered : covered;
    at = clip.outer < at ? clip.outer : 0;
  }
  return shown;
}

// Plays: how much of the row of a pixel from `y` to `y + 1` is right of
// `edge` and left of `right`, the pixel's right side: positive where the
// edge goes down, negative where it goes up.
float clip_edge_right_of(ClipEdge edge, float right, float y) {
  float2 from = float2(edge.from.x, edge.from.y);
  float2 to = float2(edge.to.x, edge.to.y);
  float direction = 1.0;
  if (to.y < from.y) {
    float2 lower = from;
    from = to;
    to = lower;
    direction = -1.0;
  }
  float top = max(from.y, y);
  float bottom = min(to.y, y + 1.0);
  float height = bottom - top;
  if (height <= 0.0) {
    return 0.0;
  }
  // How far left of `right` the edge is down the row, found by how far
  // down it that is, which a slope too steep to hold can't give; what of
  // the pixel is right of it is that, no less than none and no more than
  // all of it.
  float across = to.x - from.x;
  float tall = to.y - from.y;
  float a = right - (from.x + across * ((top - from.y) / tall));
  float b = right - (from.x + across * ((bottom - from.y) / tall));
  float covered = abs(b - a) > 1e-6
    ? (clip_filled(b) - clip_filled(a)) / (b - a)
    : saturate((a + b) / 2.0);
  return direction * height * covered;
}

// Plays: the integral of how much of a pixel is covered `left` of its
// right side, none to all of it.
float clip_filled(float left) {
  if (left <= 0.0) {
    return 0.0;
  }
  if (left < 1.0) {
    return left * left / 2.0;
  }
  return left - 0.5;
}
