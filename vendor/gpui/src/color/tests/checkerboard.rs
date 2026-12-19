//! Plays: checkerboards, what they're drawn with, and backgrounds scaled to
//! device pixels.

use super::*;
use crate::{blue, hsla, linear_gradient, pattern_slash, px, red, transparent_black};

/// A checkerboard keeps its colors, `even` first, and its squares' width.
#[test]
fn a_checkerboard_keeps_its_two_colors_even_first_and_its_squares_width() {
    let board = checkerboard(red(), blue(), px(8.));
    assert_eq!(board.tag, BackgroundTag::Checkerboard);
    assert_eq!(board.colors.map(|stop| stop.color), [red(), blue()]);
    assert_eq!(board.gradient_angle_or_pattern_height, 8.);
}

/// A checkerboard is see-through only where both its colors are.
#[test]
fn a_checkerboard_is_see_through_only_where_both_its_colors_are() {
    let clear = transparent_black();
    assert!(checkerboard(clear, clear, px(8.)).is_transparent());
    assert!(!checkerboard(clear, red(), px(8.)).is_transparent());
    assert!(!checkerboard(red(), clear, px(8.)).is_transparent());
}

/// A checkerboard's squares are as wide in device pixels as they are in
/// pixels, and every other background is drawn as it is.
#[test]
fn a_checkerboards_squares_scale_to_device_pixels_and_no_other_background_does() {
    let board = checkerboard(red(), blue(), px(8.)).scale(2.);
    assert_eq!(board.gradient_angle_or_pattern_height, 16.);
    assert_eq!(board.colors.map(|stop| stop.color), [red(), blue()]);
    let others = [
        Background::from(hsla(0.3, 0.5, 0.5, 1.)),
        linear_gradient(
            45.,
            linear_color_stop(red(), 0.),
            linear_color_stop(blue(), 1.),
        ),
        pattern_slash(red(), 2., 6.),
    ];
    for background in others {
        assert_eq!(background.scale(3.), background, "{background:?}");
    }
}
