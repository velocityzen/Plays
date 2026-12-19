//! Plays: backdrops drawn with blade, off screen, from what's drawn under
//! them, and the textures they're drawn from. With no GPU here, each test
//! says so and checks nothing.

use super::super::BladeOffscreen;
use super::*;
use crate::{
    BackdropStyle, Background, ContentMask, Corners, DevicePixels, Hsla, Pixels, Quad, Scene, Size,
    blue, offscreen::half_to_f32, point, px, red, size,
};

const WIDTH: i32 = 64;
const HEIGHT: i32 = 16;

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

fn rect(x: f32, width: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(0.)), size(px(width), px(HEIGHT as f32)))
}

/// Draw `under`, then each of `backdrops` over it as its style says, at a
/// scale of 1, `width` pixels across: the pixels drawn, row by row.
fn draw(
    offscreen: &mut BladeOffscreen,
    width: i32,
    under: &[(Bounds<Pixels>, Hsla)],
    backdrops: &[(Bounds<Pixels>, BackdropStyle)],
) -> Vec<[f32; 4]> {
    let frame = Size {
        width: DevicePixels(width),
        height: DevicePixels(HEIGHT),
    };
    let viewport = Bounds::new(point(px(0.), px(0.)), frame.map(|v| px(v.0 as f32)));
    let content_mask = ContentMask { bounds: viewport };
    let mut scene = Scene::default();
    for (bounds, color) in under {
        scene.insert_primitive(Quad {
            order: 0,
            border_style: Default::default(),
            bounds: bounds.scale(1.),
            content_mask: content_mask.scale(1.),
            background: Background::from(*color),
            border_color: Default::default(),
            corner_radii: Default::default(),
            border_widths: Default::default(),
            corner_smoothing: 0.,
            clip_shape: 0,
        });
    }
    for (bounds, style) in backdrops {
        scene.insert_primitive(Backdrop::new(
            *bounds,
            Corners::default(),
            0.,
            *style,
            content_mask.clone(),
            1.,
            1.,
        ));
    }
    scene.finish();
    offscreen.render(&scene, frame).expect("drawn");
    let mut halves = Vec::new();
    offscreen.read(&mut halves);
    halves
        .chunks_exact(4)
        .map(|pixel| [pixel[0], pixel[1], pixel[2], pixel[3]].map(half_to_f32))
        .collect()
}

/// Red on the left half, blue on the right.
fn halves() -> [(Bounds<Pixels>, Hsla); 2] {
    [(rect(0., 32.), red()), (rect(32., 32.), blue())]
}

/// The pixel `x` across, in the middle row, of a picture `WIDTH` across.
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
/// to the pixel, grey, or black, and leaves what's around it as it was.
#[test]
fn a_backdrop_shows_whats_under_it_as_its_style_says_and_leaves_whats_around_it() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let mut draw = |backdrops: &[_]| draw(&mut offscreen, WIDTH, &halves(), backdrops);
    let plain = draw(&[]);
    let (left, red_under, blue_under, right) = (8, 20, 44, 56);
    let shown = draw(&[middle(BackdropStyle::default())]);
    for x in [left, red_under, 31, 32, blue_under, right] {
        assert!(
            near(at(&shown, x), at(&plain, x)),
            "{x}: {:?}",
            at(&shown, x)
        );
    }
    let grey = draw(&[middle(BackdropStyle {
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
    let black = draw(&[middle(BackdropStyle {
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

/// Two backdrops in one batch are both drawn.
#[test]
fn each_backdrop_of_a_batch_is_drawn() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let black = BackdropStyle {
        brightness: 0.,
        ..Default::default()
    };
    let pixels = draw(
        &mut offscreen,
        WIDTH,
        &halves(),
        &[(rect(4., 8.), black), (rect(52., 8.), black)],
    );
    for x in [8, 56] {
        assert!(near(at(&pixels, x), [0., 0., 0., 1.]), "{x}");
    }
}

/// A blurred backdrop mixes red and blue where they meet under it, from
/// the levels it reads, and what's beside it stays as drawn.
#[test]
fn a_blurred_backdrop_mixes_whats_under_it_where_it_meets() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let style = BackdropStyle {
        blur: px(8.),
        ..Default::default()
    };
    let blurred = draw(&mut offscreen, WIDTH, &halves(), &[middle(style)]);
    for x in [31, 32] {
        let [r, _, b, _] = at(&blurred, x);
        assert!(r > 0.2 && r < 0.8 && b > 0.2 && b < 0.8, "{x}: {r} {b}");
    }
    assert!(near(at(&blurred, 8), [1., 0., 0., 1.]));
}

/// A backdrop of the colors around shows the whole picture mixed into one
/// color, as each level is halved from the one before, down to the last:
/// mostly red, from a red picture with a blue stripe 16 pixels wide down
/// its middle, not the blue at its own middle.
#[test]
fn a_backdrop_of_the_colors_around_shows_the_whole_picture_mixed_not_its_middle() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let under = [
        (rect(0., 24.), red()),
        (rect(24., 16.), blue()),
        (rect(40., 24.), red()),
    ];
    let around = BackdropStyle {
        average: 1.,
        ..Default::default()
    };
    let pixels = draw(&mut offscreen, WIDTH, &under, &[middle(around)]);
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
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let plain = draw(&mut offscreen, WIDTH, &halves(), &[]);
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
        let pixels = draw(&mut offscreen, WIDTH, &halves(), &backdrops);
        let changed = (0..WIDTH).filter(|x| !near(at(&pixels, *x), at(&plain, *x)));
        assert_eq!(changed.count(), 0, "{backdrops:?}");
    }
}

/// The textures are made when a frame first has backdrops, for its size,
/// and made again for a frame of another size, which shows its backdrops
/// as they are; none are made for a frame with none.
#[test]
fn the_textures_are_made_for_the_first_frame_with_backdrops_and_again_for_another_size() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let made = |offscreen: &BladeOffscreen| {
        let textures = offscreen.renderer.backdrop_textures.as_ref();
        textures.map(|textures| (textures.size.width, textures.levels.len()))
    };
    let black = BackdropStyle {
        brightness: 0.,
        ..Default::default()
    };
    draw(&mut offscreen, WIDTH, &halves(), &[]);
    assert_eq!(made(&offscreen), None);
    draw(&mut offscreen, 32, &halves(), &[(rect(8., 16.), black)]);
    assert_eq!(made(&offscreen), Some((32, BACKDROP_LEVELS)));
    let plain = draw(&mut offscreen, WIDTH, &halves(), &[]);
    let shown = draw(
        &mut offscreen,
        WIDTH,
        &halves(),
        &[middle(Default::default())],
    );
    assert_eq!(made(&offscreen), Some((WIDTH as u32, BACKDROP_LEVELS)));
    for x in [20, 31, 32, 44] {
        assert!(near(at(&shown, x), at(&plain, x)), "{x}");
    }
}
