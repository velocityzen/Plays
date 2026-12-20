// Plays: the extent and exponent of a corner of `corner_radius` with
// `smoothing` (see `Quad::corner_smoothing`). A smoothed corner is a
// superellipse, |x|^n + |y|^n = extent^n from the corner's center: it curves
// over (1 + e) times the radius with exponent 2 + e * 10/3, where e is the
// smoothing, or less when the quad has no room for it. Its curvature is zero
// where it meets the straight sides, so there is no kink there. 0.6 makes
// exponent 4 over 1.6 times the radius, close to Apple's continuous corners.
// A corner as round as the quad allows, or without smoothing, stays a
// circular arc (exponent 2), drawn exactly as before.
float2 squircle_corner(float corner_radius, float2 half_size, float smoothing) {
  float room = min(half_size.x, half_size.y);
  if (smoothing <= 0.0 || corner_radius <= 0.0 || room <= 0.0) {
    return float2(corner_radius, 2.0);
  }
  float radius = min(corner_radius, room);
  float e = clamp(room / radius - 1.0, 0.0, smoothing);
  return float2(radius * (1.0 + e), 2.0 + e * (10.0 / 3.0));
}

// Plays: `quad_sdf`, with the corners as far superellipses as `smoothing`
// says (see `squircle_corner`); without smoothing it is `quad_sdf`.
float quad_sdf_smoothed(float2 point, Bounds_ScaledPixels bounds,
                        Corners_ScaledPixels corner_radii, float smoothing) {
  float2 half_size = float2(bounds.size.width, bounds.size.height) / 2.0;
  float2 center = float2(bounds.origin.x, bounds.origin.y) + half_size;
  float2 center_to_point = point - center;
  float2 corner = squircle_corner(pick_corner_radius(center_to_point, corner_radii),
                                  half_size, smoothing);
  float2 corner_center_to_point = fabs(center_to_point) - half_size + corner.x;
  return corner.y == 2.0
    ? quad_sdf_impl(corner_center_to_point, corner.x)
    : squircle_sdf(corner_center_to_point, corner.x, corner.y);
}

// Plays: signed distance of a point from a superellipse corner, positive
// outside. `corner_center_to_point` is from the corner's center, both
// components > 0, and `radii` its extent along x and y.
float squircle_corner_sdf(float2 corner_center_to_point, float2 radii, float exponent) {
  float2 r = max(radii, float2(0.001));
  float2 a = corner_center_to_point / r;
  float norm = pow(pow(a.x, exponent) + pow(a.y, exponent), 1.0 / exponent);
  if (norm < 0.001) {
    return -min(r.x, r.y);
  }
  // Divided by the length of the gradient, so near the edge it is a
  // distance in pixels and antialiasing and borders are even all round.
  float2 gradient = pow(a / norm, float2(exponent - 1.0)) / r;
  return (norm - 1.0) / max(length(gradient), 0.0001);
}

// Plays: `quad_sdf_impl` for a superellipse corner.
float squircle_sdf(float2 corner_center_to_point, float extent, float exponent) {
  if (corner_center_to_point.x > 0.0 && corner_center_to_point.y > 0.0) {
    return squircle_corner_sdf(corner_center_to_point, float2(extent), exponent);
  }
  return max(corner_center_to_point.x, corner_center_to_point.y) - extent;
}
