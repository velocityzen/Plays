//! Plays: blurs and shapes drawn with blade, off screen, and the textures
//! they're drawn in. With no GPU here, each test says so and checks
//! nothing.

use super::super::BladeOffscreen;
use super::*;
use crate::{
    Background, Blur, Bounds, ContentMask, DevicePixels, Pixels, Point, Quad, Scene,
    offscreen::half_to_f32, point, px, size, white,
};

const WIDTH: i32 = 32;
const HEIGHT: i32 = 8;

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

fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
}

fn white_quad(bounds: Bounds<Pixels>) -> (Bounds<Pixels>, Background) {
    (bounds, Background::from(white()))
}

/// What a frame draws: quads in a blur, or in a shape grown by `grown`
/// across and down and cut out by `cuts`, laid within `clip`.
#[derive(Default)]
struct Drawn<'a> {
    blurred: &'a [(Bounds<Pixels>, Background)],
    blur: Option<Blur>,
    shape: Option<([f32; 2], &'a [(Bounds<Pixels>, Background)])>,
    clip: Option<&'a [[Point<Pixels>; 2]]>,
}

/// Draw `drawn` at a scale of 1, `width` pixels across: the pixels drawn,
/// row by row.
fn draw(offscreen: &mut BladeOffscreen, width: i32, drawn: Drawn) -> Vec<[f32; 4]> {
    let frame = Size {
        width: DevicePixels(width),
        height: DevicePixels(HEIGHT),
    };
    let viewport = Bounds::new(point(px(0.), px(0.)), frame.map(|v| px(v.0 as f32)));
    let content_mask = ContentMask { bounds: viewport }.scale(1.);
    let mut scene = Scene::default();
    let clip_shape = drawn.clip.map_or(0, |edges| {
        let edges = edges.iter().map(|edge| edge.map(|point| point.scale(1.)));
        scene.push_clip_shape(edges, false, 0)
    });
    let blur = drawn.blur.unwrap_or_default();
    match drawn.shape {
        Some((grown, _)) => scene.push_shape(grown, blur, content_mask.clone(), clip_shape),
        None if drawn.blur.is_some() => scene.push_blur(blur, content_mask.clone(), clip_shape),
        None => {}
    }
    let quad = |(bounds, background): &(Bounds<Pixels>, Background)| Quad {
        order: 0,
        border_style: Default::default(),
        bounds: bounds.scale(1.),
        content_mask: content_mask.clone(),
        background: *background,
        border_color: Default::default(),
        corner_radii: Default::default(),
        border_widths: Default::default(),
        corner_smoothing: 0.,
        clip_shape: 0,
    };
    for blurred in drawn.blurred {
        scene.insert_primitive(quad(blurred));
    }
    if let Some((_, cuts)) = drawn.shape {
        scene.cut_shape();
        for cut in cuts {
            scene.insert_primitive(quad(cut));
        }
    }
    if drawn.shape.is_some() || drawn.blur.is_some() {
        scene.pop_blur();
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

/// How opaque the pixel at `x` across and `y` down is, in a picture
/// `WIDTH` across.
fn alpha(pixels: &[[f32; 4]], x: i32, y: i32) -> f32 {
    pixels[(y * WIDTH + x) as usize][3]
}

/// A blur spreads what's in it across as far as it reaches, all of it
/// still there, and not down, where its Gaussian is none.
#[test]
fn a_blur_spreads_whats_in_it_across_as_far_as_it_reaches() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let drawn = Drawn {
        blurred: &[white_quad(rect(14., 2., 4., 4.))],
        blur: Some(Blur {
            sigma: [1.5, 0.],
            passes: 0,
        }),
        ..Default::default()
    };
    let pixels = draw(&mut offscreen, WIDTH, drawn);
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
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let drawn = Drawn {
        blurred: &[white_quad(rect(16., 4., 1., 1.))],
        blur: Some(Blur {
            sigma: [0.; 2],
            passes: 1,
        }),
        ..Default::default()
    };
    let pixels = draw(&mut offscreen, WIDTH, drawn);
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
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let left: &[[Point<Pixels>; 2]] = &[
        [point(px(0.), px(0.)), point(px(0.), px(8.))],
        [point(px(16.), px(8.)), point(px(16.), px(0.))],
    ];
    let drawn = Drawn {
        blurred: &[white_quad(rect(14., 2., 4., 4.))],
        blur: Some(Blur {
            sigma: [1., 0.],
            passes: 0,
        }),
        clip: Some(left),
        ..Default::default()
    };
    let pixels = draw(&mut offscreen, WIDTH, drawn);
    assert!(alpha(&pixels, 15, 4) > 0.5, "{}", alpha(&pixels, 15, 4));
    assert_eq!(alpha(&pixels, 16, 4), 0.);
    assert_eq!(alpha(&pixels, 18, 4), 0.);
}

/// A blur of what shows nowhere draws nothing.
#[test]
fn a_blur_of_what_shows_nowhere_draws_nothing() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let drawn = Drawn {
        blurred: &[white_quad(rect(60., 2., 4., 4.))],
        blur: Some(Blur {
            sigma: [2., 2.],
            passes: 3,
        }),
        ..Default::default()
    };
    let pixels = draw(&mut offscreen, WIDTH, drawn);
    assert!(pixels.iter().all(|pixel| pixel[3] == 0.));
}

/// A shape's grown across as far as it says, and not down where it's
/// grown by none, then cut out by what's drawn over it.
#[test]
fn a_shape_is_grown_as_far_as_it_says_then_cut_out() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let square = [white_quad(rect(15., 3., 2., 2.))];
    let drawn = Drawn {
        blurred: &square,
        shape: Some(([3., 0.], &square)),
        ..Default::default()
    };
    let pixels = draw(&mut offscreen, WIDTH, drawn);
    for x in [12, 13, 14, 17, 18, 19] {
        let shown = alpha(&pixels, x, 4);
        assert!(shown > 0.99, "{x}: {shown}");
    }
    for x in [15, 16, 10, 21] {
        assert_eq!(alpha(&pixels, x, 4), 0., "{x}");
    }
    assert!((0..WIDTH).all(|x| alpha(&pixels, x, 2) == 0.));
}

/// A shape keeps the most of what's drawn over it, neither one laid over
/// the other nor both: two halves of white are half white where they meet.
#[test]
fn a_shape_keeps_the_most_of_whats_drawn_over_it() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let half = Background::from(white().opacity(0.5));
    let drawn = Drawn {
        blurred: &[(rect(10., 2., 8., 4.), half), (rect(14., 2., 8., 4.), half)],
        shape: Some(([0.; 2], &[])),
        ..Default::default()
    };
    let pixels = draw(&mut offscreen, WIDTH, drawn);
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

/// The textures are made when a frame first has a blur, for its size,
/// kept for the next frame of that size, and made again for a frame of
/// another size; none are made for a frame with none.
#[test]
fn the_textures_are_made_for_the_first_frame_with_a_blur_and_again_for_another_size() {
    let Some(mut offscreen) = offscreen() else {
        return;
    };
    let made = |offscreen: &BladeOffscreen| {
        let textures = offscreen.renderer.blur_textures.as_ref();
        textures.map(|textures| {
            (
                textures.size.width,
                textures.textures.map(|(texture, _)| texture),
            )
        })
    };
    let square = [white_quad(rect(8., 2., 4., 4.))];
    let blurred = || Drawn {
        blurred: &square,
        blur: Some(Blur {
            sigma: [1., 1.],
            passes: 0,
        }),
        ..Default::default()
    };
    draw(&mut offscreen, WIDTH, Drawn::default());
    assert!(made(&offscreen).is_none());
    draw(&mut offscreen, 16, blurred());
    let (width, first) = made(&offscreen).expect("made");
    assert_eq!(width, 16);
    assert_ne!(first[0], first[1]);
    draw(&mut offscreen, 16, blurred());
    assert_eq!(made(&offscreen), Some((16, first)));
    let pixels = draw(&mut offscreen, WIDTH, blurred());
    assert_eq!(made(&offscreen).map(|(width, _)| width), Some(WIDTH as u32));
    assert!(alpha(&pixels, 9, 4) > 0.5, "{}", alpha(&pixels, 9, 4));
}
