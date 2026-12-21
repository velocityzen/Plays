// Plays: how much of the pixel at `position` is within the window's rounded
// corners, where the app draws its own decorations: all of it where it
// rounds none. What's drawn on the window shows as much; the shadows around
// it, under its corners too, aren't cut.
fn window_shown(position: vec2<f32>) -> f32 {
    let radii = globals.window_radii;
    if (all(radii == vec4<f32>(0.0))) {
        return 1.0;
    }
    let shape = Bounds(globals.window_shape.xy, globals.window_shape.zw);
    let corners = Corners(radii.x, radii.y, radii.z, radii.w);
    return saturate(0.5 - quad_sdf(position, shape, corners));
}
