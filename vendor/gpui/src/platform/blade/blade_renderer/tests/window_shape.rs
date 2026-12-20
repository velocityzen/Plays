//! Plays: what blade draws on a window clipped to its rounded shape, off
//! screen. With no GPU here, each test says so and checks nothing.

use super::super::BladeOffscreen;
use super::*;
use crate::{
    Background, ContentMask, DevicePixels, Pixels, Quad, Scene, Size, offscreen::half_to_f32,
    point, px, red, size,
};

/// What draws off screen with blade, or `None`, saying so, with no GPU.
fn offscreen() -> Option<BladeOffscreen> {
    match BladeOffscreen::new() {
        Ok(offscreen) => Some(offscreen),
        Err(err) => {
            eprintln!("skipped: no GPU here ({err:#})");
            None
        }
    }
}

const AT: Size<DevicePixels> = Size {
    width: DevicePixels(16),
    height: DevicePixels(16),
};

/// A shape 2 from the left and 3 from the top, 12 wide and 10 high.
fn shape() -> Bounds<ScaledPixels> {
    Bounds::new(
        point(ScaledPixels(2.), ScaledPixels(3.)),
        size(ScaledPixels(12.), ScaledPixels(10.)),
    )
}

fn radii(
    top_left: f32,
    top_right: f32,
    bottom_right: f32,
    bottom_left: f32,
) -> Corners<ScaledPixels> {
    Corners {
        top_left: ScaledPixels(top_left),
        top_right: ScaledPixels(top_right),
        bottom_right: ScaledPixels(bottom_right),
        bottom_left: ScaledPixels(bottom_left),
    }
}

/// Draws red over all of a frame 16 by 16, and reads back what it drew,
/// row by row.
fn draw_red(offscreen: &mut BladeOffscreen) -> Vec<[f32; 4]> {
    let bounds: Bounds<Pixels> = Bounds::new(point(px(0.), px(0.)), size(px(16.), px(16.)));
    let mut scene = Scene::default();
    scene.insert_primitive(Quad {
        order: 0,
        border_style: Default::default(),
        bounds: bounds.scale(1.),
        content_mask: ContentMask { bounds }.scale(1.),
        background: Background::from(red()),
        border_color: Default::default(),
        corner_radii: Default::default(),
        border_widths: Default::default(),
        corner_smoothing: 0.,
        clip_shape: 0,
    });
    scene.finish();
    offscreen.render(&scene, AT).unwrap();
    let mut halves = Vec::new();
    offscreen.read(&mut halves);
    halves
        .chunks_exact(4)
        .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]].map(half_to_f32))
        .collect()
}

const RED: [f32; 4] = [1., 0., 0., 1.];
const NONE: [f32; 4] = [0.; 4];

/// The shape and the radii are kept in device pixels as the shaders read
/// them: the shape's left, top, width and height, and the radii from the
/// top left corner round to the bottom left.
#[test]
fn the_shape_and_its_radii_are_kept_as_the_shaders_read_them() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    offscreen
        .renderer
        .set_window_shape(shape(), radii(1., 2., 3., 4.));
    assert_eq!(offscreen.renderer.window_shape, [2., 3., 12., 10.]);
    assert_eq!(offscreen.renderer.window_radii, [1., 2., 3., 4.]);
}

/// What's drawn on the window shows within its shape, where each corner
/// is rounded by its own radius, and nowhere outside it.
#[test]
fn what_is_drawn_shows_within_the_shape_each_corner_rounded_by_its_own_radius() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    offscreen
        .renderer
        .set_window_shape(shape(), radii(4., 0., 5., 0.));
    let drawn = draw_red(&mut offscreen);
    let at = |x: usize, y: usize| drawn[y * 16 + x];
    for (x, y) in [(0, 0), (1, 8), (8, 1), (15, 8), (8, 14), (15, 15)] {
        assert_eq!(at(x, y), NONE, "{x}, {y}, outside the shape");
    }
    for (x, y) in [(8, 8), (13, 3), (2, 12), (3, 8), (8, 4)] {
        assert_eq!(at(x, y), RED, "{x}, {y}, within the shape");
    }
    assert_eq!(at(2, 3), NONE, "the top left corner, rounded by 4");
    assert_eq!(at(13, 12), NONE, "the bottom right corner, rounded by 5");
}

/// With no radii, nothing is clipped, however the shape is.
#[test]
fn with_no_radii_nothing_is_clipped() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    offscreen
        .renderer
        .set_window_shape(shape(), radii(0., 0., 0., 0.));
    assert!(draw_red(&mut offscreen).iter().all(|pixel| *pixel == RED));
}
