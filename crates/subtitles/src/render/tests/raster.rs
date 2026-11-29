use gpui::Rgba;

use super::*;
use crate::render::testing::{Canvas, canvas};

/// One channel, straight over black.
struct Gray {
    width: usize,
    pixels: Vec<f32>,
}

impl Target for Gray {
    fn size(&self) -> (usize, usize) {
        (self.width, self.pixels.len() / self.width)
    }

    fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        srgb
    }

    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32) {
        let pixel = &mut self.pixels[y * self.width + x];
        *pixel = signal[0] * alpha + *pixel * (1.0 - alpha);
    }
}

#[test]
fn a_clipped_target_takes_only_pixels_centered_within_or_outside() {
    let blended = |rect: [f32; 4], inverse: bool| {
        let mut target = Gray {
            width: 4,
            pixels: vec![0.0; 4],
        };
        let mut clipped = Clipped {
            target: &mut target,
            rect,
            inverse,
        };
        for x in 0..4 {
            clipped.blend(x, 0, [1.0; 3], 1.0);
        }
        assert_eq!(clipped.size(), (4, 1));
        assert_eq!(clipped.signal([0.5; 3]), [0.5; 3]);
        target.pixels
    };
    assert_eq!(blended([1.0, 0.0, 3.0, 1.0], false), [0.0, 1.0, 1.0, 0.0]);
    assert_eq!(blended([1.0, 0.0, 3.0, 1.0], true), [1.0, 0.0, 0.0, 1.0]);
    // In if its center is: on the left and top, not the right and bottom.
    assert_eq!(blended([1.5, 0.5, 3.5, 1.0], false), [0.0, 1.0, 1.0, 0.0]);
    assert_eq!(blended([1.6, 0.0, 3.6, 1.0], false), [0.0, 0.0, 1.0, 1.0]);
    assert_eq!(blended([0.0, 0.0, 3.5, 0.5], false), [0.0; 4]);
}

/// The edges of a contour through `points`, closed.
fn closed(points: &[[f32; 2]]) -> Vec<Edge> {
    let next = points.iter().cycle().skip(1);
    points
        .iter()
        .zip(next)
        .map(|(from, to)| [*from, *to])
        .collect()
}

#[test]
fn a_shaped_target_takes_pixels_as_much_as_its_drawing_covers_them() {
    let triangle = closed(&[[0.0, 0.0], [4.0, 0.0], [0.0, 4.0]]);
    let blended = |inverse: bool| {
        let mut target = Gray {
            width: 5,
            pixels: vec![0.0; 25],
        };
        let mut shaped = Shaped::new(&mut target, triangle.clone(), inverse);
        for (x, y) in (0..5).flat_map(|y| (0..5).map(move |x| (x, y))) {
            shaped.blend(x, y, [1.0; 3], 0.5);
        }
        assert_eq!(shaped.size(), (5, 5));
        assert_eq!(shaped.signal([0.5; 3]), [0.5; 3]);
        target.pixels
    };
    let within = blended(false);
    let outside = blended(true);
    for (at, (within, outside)) in within.iter().zip(&outside).enumerate() {
        let covered = crate::ass::coverage(&triangle, (at % 5) as f32, (at / 5) as f32);
        assert_eq!(*within, 0.5 * covered, "at {at}");
        assert_eq!(*outside, 0.5 * (1.0 - covered), "at {at}");
    }
    assert_eq!(within[0], 0.5);
    assert_eq!(within[3], 0.25, "half where the slant crosses");
    assert_eq!(within[4], 0.0);
    // Nothing drawn, nothing within, everything outside.
    let mut target = Gray {
        width: 2,
        pixels: vec![0.0; 2],
    };
    Shaped::new(&mut target, Vec::new(), false).blend(0, 0, [1.0; 3], 1.0);
    Shaped::new(&mut target, Vec::new(), true).blend(1, 0, [1.0; 3], 1.0);
    assert_eq!(target.pixels, [0.0, 1.0]);
}

/// A pixel that keeps the alpha of each blend.
struct Alphas(Vec<f32>);

impl Target for Alphas {
    fn size(&self) -> (usize, usize) {
        (1, 1)
    }

    fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        srgb
    }

    fn blend(&mut self, _: usize, _: usize, _: [f32; 3], alpha: f32) {
        self.0.push(alpha);
    }
}

#[test]
fn a_sliver_of_a_drawing_blends_a_pixel_with_something_or_not_at_all() {
    // It covers less of the pixel than half of it is an f32 of.
    let sliver = closed(&[
        [0.0, -1.0],
        [0.019_446_691, 6.101_58e-36],
        [0.019_446_691, 2.207_410_7e-38],
    ]);
    let mut target = Alphas(Vec::new());
    for inverse in [false, true] {
        Shaped::new(&mut target, sliver.clone(), inverse).blend(0, 0, [1.0; 3], 0.5);
    }
    assert_eq!(target.0, [0.5]);
}

#[gpui::test]
fn a_shaped_paint_is_clipped_to_its_drawing_scaled_to_the_target(cx: &mut gpui::TestAppContext) {
    let text_system = cx.update(|cx| cx.text_system().clone());
    // A box across a row, clipped to the left of 2¼ across as laid out:
    // drawn twice as big, the left of 4½.
    let shaped = |inverse| Paint::Shaped {
        edges: Arc::from(closed(&[[0.0, 0.0], [2.25, 0.0], [2.25, 1.0], [0.0, 1.0]])),
        inverse,
        paints: vec![Paint::Box {
            bounds: Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(5.), px(1.)),
            },
            radius: px(0.),
            color: Hsla::white(),
        }],
    };
    for (inverse, expected) in [
        (false, [1.0, 1.0, 1.0, 1.0, 0.5, 0.0, 0.0, 0.0, 0.0, 0.0]),
        (true, [0.0, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 1.0, 1.0]),
    ] {
        let mut target = Gray {
            width: 10,
            pixels: vec![0.0; 10],
        };
        draw_text(
            &mut TwiceTallGray(&mut target),
            &[shaped(inverse)],
            &text_system,
        );
        assert_eq!(target.pixels, expected, "inverse: {inverse}");
    }
}

/// A row of gray pixels, as the first of twice `TEXT_HEIGHT` rows: drawn
/// at twice the size it's laid out at.
struct TwiceTallGray<'a>(&'a mut Gray);

impl Target for TwiceTallGray<'_> {
    fn size(&self) -> (usize, usize) {
        (self.0.width, 2 * TEXT_HEIGHT as usize)
    }

    fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        srgb
    }

    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32) {
        if y == 0 {
            self.0.blend(x, y, signal, alpha);
        }
    }
}

#[test]
fn samples_bitmaps_the_way_they_are_turned() {
    // A 2 x 1 image, white on the left and clear on the right, turned a
    // quarter clockwise into a 1 x 2 spot: white goes to the top.
    let pixels = [255, 255, 255, 255, 0, 0, 0, 0];
    let image = Image::from_bgra(2, 1, pixels.to_vec()).unwrap();
    let turned = ContentTransform {
        origin: [0.0, 1.0],
        across: [0.0, -1.0],
        down: [1.0, 0.0],
    };
    let mut target = Gray {
        width: 1,
        pixels: vec![0.0; 2],
    };
    draw_image(&mut target, &image, [0.0, 0.0, 1.0, 1.0], turned);
    assert_eq!(target.pixels, [1.0, 0.0]);
}

#[test]
fn a_translucent_bitmap_blends_in_its_own_color() {
    // Half clear white over black: half white, not darkened by its alpha.
    let image = Image::from_bgra(1, 1, vec![255, 255, 255, 128]).unwrap();
    let mut target = Gray {
        width: 1,
        pixels: vec![0.0],
    };
    draw_image(
        &mut target,
        &image,
        [0.0, 0.0, 1.0, 1.0],
        ContentTransform::IDENTITY,
    );
    assert!(
        (target.pixels[0] - 128.0 / 255.0).abs() < 1e-4,
        "{}",
        target.pixels[0]
    );
}

#[test]
fn draws_bitmaps_and_boxes_over_the_picture() {
    let mut picture = canvas(8, 8, |_, _| [0; 3]);
    // A 2 x 2 image: opaque white on the left, clear on the right.
    let pixels = [
        255, 255, 255, 255, 0, 0, 0, 0, //
        255, 255, 255, 255, 0, 0, 0, 0,
    ];
    let image = Image::from_bgra(2, 2, pixels.to_vec()).unwrap();
    draw_image(
        &mut picture,
        &image,
        [0.5, 0.5, 0.5, 0.5],
        ContentTransform::IDENTITY,
    );
    let at = |canvas: &Canvas, x: usize, y: usize| canvas.pixels[y * canvas.width + x];
    assert_eq!(at(&picture, 4, 4), [65535; 3]);
    assert_eq!(at(&picture, 7, 7), [0; 3]);
    assert_eq!(at(&picture, 3, 3), [0; 3]);

    let mut picture = canvas(8, 8, |_, _| [0; 3]);
    let bounds = Bounds {
        origin: point(px(1.), px(1.)),
        size: size(px(2.), px(2.)),
    };
    let red = Hsla::from(Rgba {
        r: 1.0,
        g: 0.0,
        b: 0.0,
        a: 0.5,
    });
    fill_rounded(&mut picture, bounds, 0.0, red, 2.0);
    assert_eq!(at(&picture, 2, 2), [32768, 0, 0]);
    assert_eq!(at(&picture, 5, 5), [32768, 0, 0]);
    assert_eq!(at(&picture, 1, 1), [0; 3]);
    assert_eq!(at(&picture, 6, 6), [0; 3]);
}

#[test]
fn a_row_holds_the_most_within_reach_of_each_pixel() {
    let (mut most, mut blocks) = (Vec::new(), Vec::new());
    let row = [0, 5, 0, 0, 9, 0, 0, 0, 1];
    row_most(&row, 0, &mut most, &mut blocks);
    assert_eq!(most, row);
    row_most(&row, 1, &mut most, &mut blocks);
    assert_eq!(most, [5, 5, 5, 9, 9, 9, 0, 1, 1]);
    row_most(&row, 3, &mut most, &mut blocks);
    assert_eq!(most, [5, 9, 9, 9, 9, 9, 9, 9, 1]);
    row_most(&row, 20, &mut most, &mut blocks);
    assert_eq!(most, [9; 9]);
}

/// How much each pixel of `shapes`' shape is covered, row by row.
fn coverage(shapes: &Shapes) -> Vec<Vec<f32>> {
    let width = shapes.shape.width();
    let rows = shapes.shape.pixels.chunks_exact(width);
    rows.map(|row| row.iter().map(|&pixel| covered(pixel)).collect())
        .collect()
}

/// `seen` within a hundredth of `expected`, pixel by pixel.
fn near_all(seen: &[Vec<f32>], expected: &[[f32; 9]]) {
    assert_eq!(seen.len(), expected.len());
    for (seen, expected) in seen.iter().zip(expected) {
        let near = seen.iter().zip(expected).all(|(s, e)| (s - e).abs() < 0.01);
        assert!(near, "{seen:?}, not {expected:?}");
    }
}

#[test]
fn a_shape_grows_by_an_ellipse_softly_past_its_edges() {
    let dot = |grown: [f32; 2]| {
        let mut shapes = Shapes::default();
        shapes.shape.clear((9, 7), [0, 0, 9, 7]);
        shapes.shape.blend(4, 3, [1.0; 3], 1.0);
        shapes.grow(grown);
        coverage(&shapes)
    };
    let none = [0.0; 9];
    // Three across and two down: its rows above and below narrower, as
    // far as they reach, by as much as they reach past a pixel.
    let edge = 3.0 * 0.75_f32.sqrt() - 2.0;
    near_all(
        &dot([3.0, 2.0]),
        &[
            none,
            [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
            [0.0, edge, 1.0, 1.0, 1.0, 1.0, 1.0, edge, 0.0],
            [0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0],
            [0.0, edge, 1.0, 1.0, 1.0, 1.0, 1.0, edge, 0.0],
            [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
            none,
        ],
    );
    // One and a half down: the rows past it by half.
    let edge = (1.0 - (1.0_f32 / 1.5).powi(2)).sqrt();
    near_all(
        &dot([1.0, 1.5]),
        &[
            none,
            [0.0, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, edge, 1.0, edge, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, edge, 1.0, edge, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 0.0, 0.5, 0.0, 0.0, 0.0, 0.0],
            none,
        ],
    );
    // Across alone, and not at all.
    let mut across = [none; 7];
    across[3] = [0.0, 0.0, 0.5, 1.0, 1.0, 1.0, 0.5, 0.0, 0.0];
    near_all(&dot([1.5, 0.0]), &across);
    let mut not = [none; 7];
    not[3][4] = 1.0;
    near_all(&dot([0.0, 0.0]), &not);
}

#[test]
fn a_shape_is_laid_once_in_the_color_covering_it_most_cut_out_where_its_cut_covers() {
    let mut target = Gray {
        width: 4,
        pixels: vec![0.0; 4],
    };
    let mut shapes = Shapes::default();
    shapes.shape.clear((4, 1), [0, 0, 4, 1]);
    for _ in 0..3 {
        for x in 0..4 {
            shapes.shape.blend(x, 0, [1.0; 3], 0.5);
        }
    }
    shapes.shape.blend(3, 0, [0.5; 3], 0.75);
    shapes.shape.blend(0, 0, [0.5; 3], 0.25);
    // Outside it, nothing is drawn.
    shapes.shape.blend(4, 0, [1.0; 3], 1.0);
    shapes.cut.clear((4, 1), [0, 0, 4, 1]);
    shapes.cut.blend(1, 0, [0.0; 3], 1.0);
    shapes.cut.blend(2, 0, [0.0; 3], 0.5);
    shapes.lay(&mut target, true);
    let expected = [0.5, 0.0, 0.25, 0.375];
    for (seen, expected) in target.pixels.iter().zip(expected) {
        assert!((seen - expected).abs() < 0.005, "{:?}", target.pixels);
    }
    // Uncut.
    let mut target = Gray {
        width: 4,
        pixels: vec![0.0; 4],
    };
    shapes.lay(&mut target, false);
    assert!(
        (target.pixels[1] - 0.5).abs() < 0.005,
        "{:?}",
        target.pixels
    );
}

#[test]
fn a_see_through_paint_cuts_made_opaque_and_an_opaque_one_doesnt() {
    let bounds = Bounds {
        origin: point(px(0.), px(0.)),
        size: size(px(1.), px(1.)),
    };
    let paint = |a: f32| Paint::Box {
        bounds,
        radius: px(0.),
        color: Hsla::from(Rgba {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a,
        }),
    };
    let mut faint = paint(0.5);
    assert!(cuts(&mut faint));
    assert!(matches!(faint, Paint::Box { color, .. } if color.a == 1.0));
    assert!(cuts(&mut paint(0.0)));
    assert!(!cuts(&mut paint(1.0)));
    let mut clipped = Paint::Clipped {
        bounds,
        inverse: false,
        paints: vec![paint(0.5)],
    };
    assert!(!cuts(&mut clipped));
    let mut shaped = Paint::Shaped {
        edges: Arc::from([[[0.0, 0.0], [0.0, 1.0]]]),
        inverse: false,
        paints: vec![paint(0.5)],
    };
    assert!(!cuts(&mut shaped));
}

#[gpui::test]
fn boxes_drawn_as_one_shape_are_grown_and_laid_once(cx: &mut gpui::TestAppContext) {
    let text_system = cx.update(|cx| cx.text_system().clone());
    let at = |x: f32, y: f32, width: f32, a: f32| Paint::Box {
        bounds: Bounds {
            origin: point(px(x), px(y)),
            size: size(px(width), px(1.)),
        },
        radius: px(0.),
        color: Hsla::from(Rgba {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a,
        }),
    };
    // Two boxes half over black that overlap, grown a pixel across, cut
    // out where the box it's cut by covers it; drawn TEXT_HEIGHT tall.
    let shape = Paint::Shape {
        paints: vec![at(2.0, 0.0, 3.0, 0.5), at(4.0, 0.0, 3.0, 0.5)],
        grown: [1.0, 0.0],
        cut: vec![at(6.0, 0.0, 1.0, 1.0)],
    };
    let mut target = Gray {
        width: 10,
        pixels: vec![0.0; 10],
    };
    let mut target_tall = TallGray(&mut target);
    draw_text(&mut target_tall, &[shape], &text_system);
    let expected = [0.0, 0.5, 0.5, 0.5, 0.5, 0.5, 0.0, 0.5, 0.0, 0.0];
    for (seen, expected) in target.pixels.iter().zip(expected) {
        assert!((seen - expected).abs() < 0.005, "{:?}", target.pixels);
    }
}

#[gpui::test]
fn a_shape_reaches_the_pixels_its_soft_edges_grow_into(cx: &mut gpui::TestAppContext) {
    let text_system = cx.update(|cx| cx.text_system().clone());
    // A box a tenth into pixels 10 and 12, grown two and a half across:
    // its tenths soften the pixels three away by half, past where the box
    // itself reaches grown.
    let shape = Paint::Shape {
        paints: vec![Paint::Box {
            bounds: Bounds {
                origin: point(px(10.9), px(0.)),
                size: size(px(1.2), px(1.)),
            },
            radius: px(0.),
            color: Hsla::white(),
        }],
        grown: [2.5, 0.0],
        cut: vec![],
    };
    let mut target = Gray {
        width: 20,
        pixels: vec![0.0; 20],
    };
    draw_text(&mut TallGray(&mut target), &[shape], &text_system);
    let mut expected = [0.0; 20];
    expected[7..=15].copy_from_slice(&[0.05, 0.5, 1.0, 1.0, 1.0, 1.0, 1.0, 0.5, 0.05]);
    for (seen, expected) in target.pixels.iter().zip(expected) {
        assert!((seen - expected).abs() < 0.005, "{:?}", target.pixels);
    }
}

/// A row of gray pixels, as the first of `TEXT_HEIGHT` rows: drawn at the
/// size it's laid out at.
struct TallGray<'a>(&'a mut Gray);

impl Target for TallGray<'_> {
    fn size(&self) -> (usize, usize) {
        (self.0.width, TEXT_HEIGHT as usize)
    }

    fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        srgb
    }

    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32) {
        if y == 0 {
            self.0.blend(x, y, signal, alpha);
        }
    }
}

#[gpui::test]
fn a_cut_past_its_shape_cuts_nothing_there(cx: &mut gpui::TestAppContext) {
    let text_system = cx.update(|cx| cx.text_system().clone());
    let at = |y: f32| Paint::Box {
        bounds: Bounds {
            origin: point(px(2.0), px(y)),
            size: size(px(3.0), px(1.)),
        },
        radius: px(0.),
        color: Hsla::white(),
    };
    // Cut by a box rows below where it's laid, which it never reaches.
    let shape = Paint::Shape {
        paints: vec![at(0.0)],
        grown: [0.0, 0.0],
        cut: vec![at(10.0)],
    };
    let mut target = Gray {
        width: 8,
        pixels: vec![0.0; 8],
    };
    draw_text(&mut TallGray(&mut target), &[shape], &text_system);
    assert_eq!(target.pixels, [0.0, 0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 0.0]);
}
