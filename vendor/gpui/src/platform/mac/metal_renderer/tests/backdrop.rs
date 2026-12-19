//! Plays: backdrops drawn on Metal, off screen, from what's drawn under
//! them, and the levels they're drawn from.

use std::sync::Arc;

use foreign_types::ForeignType;
use parking_lot::Mutex;

use super::super::InstanceBufferPool;
use super::*;
use crate::{
    BackdropStyle, Background, Bounds, Corners, Pixels, blue, point, px, red, render_offscreen,
    size,
};

const WIDTH: i32 = 64;
const HEIGHT: i32 = 16;

fn rect(x: f32, width: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(0.)), size(px(width), px(HEIGHT as f32)))
}

/// Red on the left half, blue on the right, then each of `backdrops` over
/// them, as `style` says: the pixels drawn, row by row.
fn drawn(backdrops: &[(Bounds<Pixels>, BackdropStyle)]) -> Vec<[f32; 4]> {
    let under = [
        (rect(0., 32.), Background::from(red())),
        (rect(32., 32.), Background::from(blue())),
    ];
    let backdrops: Vec<_> = backdrops
        .iter()
        .map(|(bounds, style)| (*bounds, Corners::default(), *style))
        .collect();
    render_offscreen(
        size(DevicePixels(WIDTH), DevicePixels(HEIGHT)),
        &under,
        &[],
        &backdrops,
    )
}

/// The pixel `x` across, in the middle row.
fn at(pixels: &[[f32; 4]], x: i32) -> [f32; 4] {
    pixels[((HEIGHT / 2) * WIDTH + x) as usize]
}

fn near(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01)
}

/// A backdrop over the middle, from 16 to 48 across, as `style` says.
fn middle(style: BackdropStyle) -> (Bounds<Pixels>, BackdropStyle) {
    (rect(16., 32.), style)
}

/// A backdrop shows what's drawn under it as its style says: as it is,
/// grey, or black, and leaves what's around it as it was.
#[test]
fn a_backdrop_shows_whats_under_it_as_its_style_says_and_leaves_whats_around_it() {
    let plain = drawn(&[]);
    let (left, red_under, blue_under, right) = (8, 20, 44, 56);
    let shown = drawn(&[middle(BackdropStyle::default())]);
    for x in [left, red_under, blue_under, right] {
        assert!(
            near(at(&shown, x), at(&plain, x)),
            "{x}: {:?}",
            at(&shown, x)
        );
    }
    let grey = drawn(&[middle(BackdropStyle {
        saturation: 0.,
        ..Default::default()
    })]);
    for x in [red_under, blue_under] {
        let [r, g, b, _] = at(&grey, x);
        assert!(
            (r - g).abs() < 0.01 && (g - b).abs() < 0.01 && r > 0.05,
            "{x}: {r} {g} {b}"
        );
    }
    let black = drawn(&[middle(BackdropStyle {
        brightness: 0.,
        ..Default::default()
    })]);
    for x in [red_under, blue_under] {
        assert!(
            near(at(&black, x), [0., 0., 0., 1.]),
            "{x}: {:?}",
            at(&black, x)
        );
    }
    for pixels in [&grey, &black] {
        assert!(near(at(pixels, left), at(&plain, left)));
        assert!(near(at(pixels, right), at(&plain, right)));
    }
}

/// A blurred backdrop mixes red and blue where they meet under it, from
/// the levels it reads, and what's beside it stays as drawn.
#[test]
fn a_blurred_backdrop_mixes_whats_under_it_where_it_meets() {
    let blurred = drawn(&[middle(BackdropStyle {
        blur: px(8.),
        ..Default::default()
    })]);
    for x in [31, 32] {
        let [r, _, b, _] = at(&blurred, x);
        assert!(r > 0.2 && r < 0.8 && b > 0.2 && b < 0.8, "{x}: {r} {b}");
    }
    assert!(near(at(&blurred, 8), at(&drawn(&[]), 8)));
}

/// A backdrop of the colors around shows the whole picture mixed into one
/// color, as each level is halved from the one before, down to the last:
/// mostly red, from a red picture with a blue stripe 16 pixels wide down
/// its middle, not the blue at its own middle.
#[test]
fn a_backdrop_of_the_colors_around_shows_the_whole_picture_mixed_not_its_middle() {
    let under = [
        (rect(0., 24.), Background::from(red())),
        (rect(24., 16.), Background::from(blue())),
        (rect(40., 24.), Background::from(red())),
    ];
    let around = BackdropStyle {
        average: 1.,
        ..Default::default()
    };
    let pixels = render_offscreen(
        size(DevicePixels(WIDTH), DevicePixels(HEIGHT)),
        &under,
        &[],
        &[(rect(16., 32.), Corners::default(), around)],
    );
    let shown: Vec<_> = (16..48).map(|x| at(&pixels, x)).collect();
    for [r, _, b, _] in &shown {
        assert!(*r > *b && *b > 0.05, "{r} {b}");
    }
    let reds = shown.iter().map(|pixel| pixel[0]);
    let (least, most) = reds.fold((f32::MAX, f32::MIN), |(least, most), red| {
        (least.min(red), most.max(red))
    });
    assert!(most - least < 0.02, "{least} to {most}");
}

/// A backdrop off screen, or faded out, leaves what's drawn as it was.
#[test]
fn a_backdrop_off_screen_or_faded_out_leaves_whats_drawn_as_it_was() {
    let plain = drawn(&[]);
    let black = BackdropStyle {
        brightness: 0.,
        ..Default::default()
    };
    let off_screen = (rect(200., 40.), black);
    let faded = middle(BackdropStyle {
        opacity: 0.,
        ..black
    });
    for backdrops in [[off_screen], [faded]] {
        let pixels = drawn(&backdrops);
        let changed = (0..WIDTH).filter(|x| !near(at(&pixels, *x), at(&plain, *x)));
        assert_eq!(changed.count(), 0, "{backdrops:?}");
    }
}

/// The levels are made once for a viewport, each half the one before, and
/// the copy as big as the viewport, made again for another size, and none
/// for an empty viewport.
#[test]
fn the_levels_are_made_once_for_a_viewport_and_again_for_another_size() {
    let mut renderer = MetalRenderer::new(Arc::new(Mutex::new(InstanceBufferPool::default())));
    let sizes = |levels: &[metal::Texture]| -> Vec<(u64, u64)> {
        levels
            .iter()
            .map(|level| (level.width(), level.height()))
            .collect()
    };
    let small = size(DevicePixels(100), DevicePixels(40));
    let levels = renderer.backdrop_levels(small).unwrap();
    assert_eq!(
        sizes(&levels),
        [
            (50, 20),
            (25, 10),
            (13, 5),
            (7, 3),
            (4, 2),
            (2, 1),
            (100, 40)
        ]
    );
    let again = renderer.backdrop_levels(small).unwrap();
    let same = |a: &[metal::Texture], b: &[metal::Texture]| {
        a.iter().zip(b).all(|(a, b)| a.as_ptr() == b.as_ptr())
    };
    assert!(same(&levels, &again));
    let big = size(DevicePixels(128), DevicePixels(64));
    let other = renderer.backdrop_levels(big).unwrap();
    assert_eq!(sizes(&other).last(), Some(&(128, 64)));
    assert!(
        !levels
            .iter()
            .zip(&other)
            .any(|(a, b)| a.as_ptr() == b.as_ptr())
    );
    let empty = size(DevicePixels(0), DevicePixels(40));
    assert!(renderer.backdrop_levels(empty).is_none());
}
