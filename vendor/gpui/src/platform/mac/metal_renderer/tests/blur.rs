//! Plays: blurs and shapes drawn on Metal, off screen, and the textures
//! they're drawn in.

use std::sync::Arc;

use foreign_types::ForeignType;
use parking_lot::Mutex;

use super::super::InstanceBufferPool;
use super::*;
use crate::{
    Background, Blur, Bounds, Pixels, Point, point, px, render_offscreen_blurred,
    render_offscreen_shaped, white,
};

const WIDTH: i32 = 32;
const HEIGHT: i32 = 8;

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

fn viewport() -> Size<DevicePixels> {
    size(DevicePixels(WIDTH), DevicePixels(HEIGHT))
}

/// How opaque the pixel at `x` across and `y` down is.
fn alpha(pixels: &[[f32; 4]], x: i32, y: i32) -> f32 {
    pixels[(y * WIDTH + x) as usize][3]
}

fn white_quad(bounds: Bounds<Pixels>) -> (Bounds<Pixels>, Background) {
    (bounds, Background::from(white()))
}

/// A blur spreads what's in it across as far as it reaches, all of it
/// still there, and not down, where its Gaussian is none.
#[test]
fn a_blur_spreads_whats_in_it_across_as_far_as_it_reaches() {
    let blur = Blur {
        sigma: [1.5, 0.],
        passes: 0,
    };
    let pixels = render_offscreen_blurred(
        viewport(),
        &[white_quad(rect(14., 2., 4., 4.))],
        &[],
        &[],
        blur,
    );
    let row: f32 = (0..WIDTH).map(|x| alpha(&pixels, x, 4)).sum();
    assert!((row - 4.).abs() < 0.02, "{row}");
    let middle = alpha(&pixels, 15, 4);
    assert!(middle > 0.5 && middle < 0.99, "{middle}");
    // It reaches 5 pixels: three deviations, rounded up.
    assert!(alpha(&pixels, 9, 4) > 0.001, "{}", alpha(&pixels, 9, 4));
    assert_eq!(alpha(&pixels, 8, 4), 0.);
    assert!((0..WIDTH).all(|x| alpha(&pixels, x, 1) == 0.));
}

/// A blur's pass spreads a pixel by [1 2 1] / 4 across and down.
#[test]
fn a_blurs_pass_spreads_a_pixel_to_those_around_it() {
    let blur = Blur {
        sigma: [0.; 2],
        passes: 1,
    };
    let pixels = render_offscreen_blurred(
        viewport(),
        &[white_quad(rect(16., 4., 1., 1.))],
        &[],
        &[],
        blur,
    );
    for ((x, y), expected) in [
        ((16, 4), 0.25),
        ((15, 4), 0.125),
        ((16, 5), 0.125),
        ((15, 3), 0.0625),
        ((14, 4), 0.),
    ] {
        let shown = alpha(&pixels, x, y);
        assert!((shown - expected).abs() < 0.002, "{x}, {y}: {shown}");
    }
}

/// A blur's laid within the clip shape it's painted in: the left half
/// here, so what it spreads past it doesn't show.
#[test]
fn a_blur_is_laid_within_its_clip_shape() {
    let left: &[[Point<Pixels>; 2]] = &[
        [point(px(0.), px(0.)), point(px(0.), px(8.))],
        [point(px(16.), px(8.)), point(px(16.), px(0.))],
    ];
    let blur = Blur {
        sigma: [1., 0.],
        passes: 0,
    };
    let pixels = render_offscreen_blurred(
        viewport(),
        &[white_quad(rect(14., 2., 4., 4.))],
        &[],
        &[(left, false)],
        blur,
    );
    assert!(alpha(&pixels, 15, 4) > 0.5, "{}", alpha(&pixels, 15, 4));
    assert_eq!(alpha(&pixels, 16, 4), 0.);
    assert_eq!(alpha(&pixels, 18, 4), 0.);
}

/// A blur of what shows nowhere draws nothing.
#[test]
fn a_blur_of_what_shows_nowhere_draws_nothing() {
    let blur = Blur {
        sigma: [2., 2.],
        passes: 3,
    };
    let pixels = render_offscreen_blurred(
        viewport(),
        &[white_quad(rect(60., 2., 4., 4.))],
        &[],
        &[],
        blur,
    );
    assert!(pixels.iter().all(|pixel| pixel[3] == 0.));
}

/// A shape's grown across as far as it says, and not down where it's
/// grown by none, then cut out by what's drawn over it.
#[test]
fn a_shape_is_grown_as_far_as_it_says_then_cut_out() {
    let square = rect(15., 3., 2., 2.);
    let pixels = render_offscreen_shaped(
        viewport(),
        &[white_quad(square)],
        &[],
        &[],
        ([3., 0.], &[white_quad(square)]),
        Blur::default(),
    );
    for x in [12, 13, 14, 17, 18, 19] {
        let shown = alpha(&pixels, x, 4);
        assert!(shown > 0.99, "{x}: {shown}");
    }
    for x in [15, 16, 10, 21] {
        assert_eq!(alpha(&pixels, x, 4), 0., "{x}");
    }
    assert!((0..WIDTH).all(|x| alpha(&pixels, x, 2) == 0.));
}

/// A shape keeps the most of what's drawn over it, not one laid over
/// another, nor both: two halves of white are half white where they meet.
#[test]
fn a_shape_keeps_the_most_of_whats_drawn_over_it() {
    let half = Background::from(white().opacity(0.5));
    let pixels = render_offscreen_shaped(
        viewport(),
        &[(rect(10., 2., 8., 4.), half), (rect(14., 2., 8., 4.), half)],
        &[],
        &[],
        ([0.; 2], &[]),
        Blur::default(),
    );
    for x in [12, 16, 20] {
        let [r, g, b, shown] = pixels[(4 * WIDTH + x) as usize];
        assert!((shown - 0.5).abs() < 0.01, "{x}: {shown}");
        // As it's laid over nothing, white as bright as it's opaque, not
        // brighter where they meet.
        for channel in [r, g, b] {
            assert!((channel - shown).abs() < 0.01, "{x}: {r} {g} {b}");
        }
    }
}

/// The textures a blur's drawn in are made once for a viewport, its size,
/// and again for another size, and none for a viewport with no width.
#[test]
fn the_textures_are_made_once_for_a_viewport_and_again_for_another_size() {
    let mut renderer = MetalRenderer::new(Arc::new(Mutex::new(InstanceBufferPool::default())));
    let small = size(DevicePixels(100), DevicePixels(40));
    let [first, second] = renderer.blur_textures(small).unwrap();
    for texture in [&first, &second] {
        assert_eq!((texture.width(), texture.height()), (100, 40));
    }
    assert_ne!(first.as_ptr(), second.as_ptr());
    let [again, _] = renderer.blur_textures(small).unwrap();
    assert_eq!(again.as_ptr(), first.as_ptr());
    let [larger, _] = renderer
        .blur_textures(size(DevicePixels(200), DevicePixels(40)))
        .unwrap();
    assert_eq!((larger.width(), larger.height()), (200, 40));
    assert!(
        renderer
            .blur_textures(size(DevicePixels(0), DevicePixels(40)))
            .is_none()
    );
}
