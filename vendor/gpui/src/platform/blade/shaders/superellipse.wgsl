// Plays: the extent and exponent of a corner of `corner_radius` with
// `smoothing` (see `Quad::corner_smoothing`). A smoothed corner is a
// superellipse, |x|^n + |y|^n = extent^n from the corner's center: it curves
// over (1 + e) times the radius with exponent 2 + e * 10/3, where e is the
// smoothing, or less when the quad has no room for it. Its curvature is zero
// where it meets the straight sides, so there is no kink there. 0.6 makes
// exponent 4 over 1.6 times the radius, close to Apple's continuous corners.
// A corner as round as the quad allows, or without smoothing, stays a
// circular arc (exponent 2), drawn exactly as before.
fn squircle_corner(corner_radius: f32, half_size: vec2<f32>, smoothing: f32) -> vec2<f32> {
    let room = min(half_size.x, half_size.y);
    if (smoothing <= 0.0 || corner_radius <= 0.0 || room <= 0.0) {
        return vec2<f32>(corner_radius, 2.0);
    }
    let radius = min(corner_radius, room);
    let e = clamp(room / radius - 1.0, 0.0, smoothing);
    return vec2<f32>(radius * (1.0 + e), 2.0 + e * (10.0 / 3.0));
}

// Plays: `quad_sdf`, with the corners as far superellipses as `smoothing`
// says (see `squircle_corner`); without smoothing it is `quad_sdf`.
fn quad_sdf_smoothed(point: vec2<f32>, bounds: Bounds, corner_radii: Corners, smoothing: f32) -> f32 {
    let half_size = bounds.size / 2.0;
    let center = bounds.origin + half_size;
    let center_to_point = point - center;
    let corner = squircle_corner(pick_corner_radius(center_to_point, corner_radii),
                                 half_size, smoothing);
    let corner_center_to_point = abs(center_to_point) - half_size + corner.x;
    if (corner.y == 2.0) {
        return quad_sdf_impl(corner_center_to_point, corner.x);
    }
    return squircle_sdf(corner_center_to_point, corner.x, corner.y);
}

// Plays: signed distance of a point from a superellipse corner, positive
// outside. `corner_center_to_point` is from the corner's center, both
// components > 0, and `radii` its extent along x and y.
fn squircle_corner_sdf(corner_center_to_point: vec2<f32>, radii: vec2<f32>, exponent: f32) -> f32 {
    let r = max(radii, vec2<f32>(0.001));
    let a = corner_center_to_point / r;
    let norm = pow(pow(a.x, exponent) + pow(a.y, exponent), 1.0 / exponent);
    if (norm < 0.001) {
        return -min(r.x, r.y);
    }
    // Divided by the length of the gradient, so near the edge it is a
    // distance in pixels and antialiasing and borders are even all round.
    let gradient = pow(a / norm, vec2<f32>(exponent - 1.0)) / r;
    return (norm - 1.0) / max(length(gradient), 0.0001);
}

// Plays: `quad_sdf_impl` for a superellipse corner.
fn squircle_sdf(corner_center_to_point: vec2<f32>, extent: f32, exponent: f32) -> f32 {
    if (corner_center_to_point.x > 0.0 && corner_center_to_point.y > 0.0) {
        return squircle_corner_sdf(corner_center_to_point, vec2<f32>(extent), exponent);
    }
    return max(corner_center_to_point.x, corner_center_to_point.y) - extent;
}
