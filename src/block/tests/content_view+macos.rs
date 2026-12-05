//! What's under video with alpha, as the GPU draws it.

use gpui::{Bounds, Corners, DevicePixels, Pixels, black, checkerboard, point, px, rgb, size};

use crate::ui::theme::player::{CHECKER_GREYS, CHECKER_SQUARE};

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

/// How bright `grey`'s red is, 0 to 1.
fn brightness(grey: u32) -> f32 {
    (grey >> 16) as f32 / 255.
}

#[test]
fn the_checkerboard_alternates_its_greys_square_by_square() {
    let [first, second] = CHECKER_GREYS.map(rgb);
    let square = f32::from(CHECKER_SQUARE);
    let (width, height) = (4 * square as usize, 2 * square as usize);
    let pixels = gpui::render_offscreen(
        size(DevicePixels(width as i32), DevicePixels(height as i32)),
        &[(
            rect(0., 0., width as f32, height as f32),
            checkerboard(first, second, CHECKER_SQUARE),
        )],
        &[],
        &[],
    );
    let [first, second] = CHECKER_GREYS.map(brightness);
    // Each square's middle, and its corners, the first grey's where the
    // square's column and row add up to an even number.
    let inset = [0, square as usize / 2, square as usize - 1];
    for column in 0..4 {
        for row in 0..2 {
            let expected = if (column + row) % 2 == 0 {
                first
            } else {
                second
            };
            for (dx, dy) in inset.iter().flat_map(|&dx| inset.map(|dy| (dx, dy))) {
                let (x, y) = (column * square as usize + dx, row * square as usize + dy);
                let [red, green, blue, alpha] = pixels[y * width + x];
                assert!(
                    (red - expected).abs() < 0.01,
                    "{x}, {y}: {red} for {expected}"
                );
                assert_eq!((red, green, alpha), (blue, blue, 1.));
            }
        }
    }
}

#[test]
fn a_hole_clears_what_its_over_and_shows_what_is_drawn_on_it() {
    // An opaque block, a hole in it with its corners rounded, and white
    // over the hole's left half.
    let pixels = gpui::render_offscreen_holed(
        size(DevicePixels(64), DevicePixels(32)),
        &[(rect(0., 0., 64., 32.), black().into())],
        &[(rect(16., 8., 32., 16.), Corners::all(px(4.)))],
        &[(rect(16., 8., 16., 16.), true)],
        &[],
    );
    let at = |x: usize, y: usize| pixels[y * 64 + x];
    assert_eq!(at(4, 4), [0., 0., 0., 1.], "around the hole");
    assert_eq!(at(40, 16), [0.; 4], "in it");
    assert_eq!(at(20, 16), [1.; 4], "drawn on it");
    // Past its top right corner's curve, it's left as it was; on it, half.
    assert_eq!(at(47, 8), [0., 0., 0., 1.], "out of its corner");
    // 3.8 px from the curve's middle, 4 px in from the corner.
    let [.., alpha] = at(47, 10);
    assert!(alpha > 0.1 && alpha < 0.9, "on its curve: {alpha}");
}
