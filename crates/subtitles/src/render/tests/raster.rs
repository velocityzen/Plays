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
        let mut shaped = Shaped::new(&mut target, &triangle, inverse);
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
    Shaped::new(&mut target, &[], false).blend(0, 0, [1.0; 3], 1.0);
    Shaped::new(&mut target, &[], true).blend(1, 0, [1.0; 3], 1.0);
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
fn a_shaped_target_takes_the_pixels_its_drawing_starts_within_in_part() {
    // From halfway into the second column and row.
    let square = closed(&[[1.5, 1.5], [3.0, 1.5], [3.0, 3.0], [1.5, 3.0]]);
    let mut target = Gray {
        width: 4,
        pixels: vec![0.0; 16],
    };
    let mut shaped = Shaped::new(&mut target, &square, false);
    for (x, y) in (0..4).flat_map(|y| (0..4).map(move |x| (x, y))) {
        shaped.blend(x, y, [1.0; 3], 1.0);
    }
    #[rustfmt::skip]
    assert_eq!(target.pixels, [
        0.0, 0.0, 0.0, 0.0,
        0.0, 0.25, 0.5, 0.0,
        0.0, 0.5, 1.0, 0.0,
        0.0, 0.0, 0.0, 0.0,
    ]);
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
        Shaped::new(&mut target, &sliver, inverse).blend(0, 0, [1.0; 3], 0.5);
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
fn a_paint_cuts_unless_its_clear() {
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
    assert!(cuts(&paint(1.0)));
    assert!(cuts(&paint(0.5)));
    assert!(!cuts(&paint(0.0)));
    let clipped = Paint::Clipped {
        bounds,
        inverse: false,
        paints: vec![paint(0.5)],
    };
    assert!(!cuts(&clipped));
    let shaped = Paint::Shaped {
        edges: Arc::from([[[0.0, 0.0], [0.0, 1.0]]]),
        inverse: false,
        paints: vec![paint(0.5)],
    };
    assert!(!cuts(&shaped));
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
fn a_blurred_shape_is_blurred_from_as_far_as_its_grown(cx: &mut gpui::TestAppContext) {
    let text_system = cx.update(|cx| cx.text_system().clone());
    // A box in pixels 10 and 11, grown four across, then blurred: from
    // pixels 6 to 15, softened a pixel past them.
    let shape = Paint::Shape {
        paints: vec![Paint::Box {
            bounds: Bounds {
                origin: point(px(10.), px(0.)),
                size: size(px(2.), px(1.)),
            },
            radius: px(0.),
            color: Hsla::white(),
        }],
        grown: [4.0, 0.0],
        cut: vec![],
    };
    let blurred = Paint::Blurred {
        blur: gpui::Blur {
            sigma: [0.5, 0.0],
            passes: 0,
        },
        paints: vec![shape],
    };
    let mut target = Gray {
        width: 24,
        pixels: vec![0.0; 24],
    };
    draw_text(&mut TallGray(&mut target), &[blurred], &text_system);
    let pixels = &target.pixels;
    assert!(pixels[6..=15].iter().all(|&seen| seen > 0.5), "{pixels:?}");
    assert!(pixels[5] > 0.05 && pixels[16] > 0.05, "{pixels:?}");
    assert!(pixels[5] < 0.5 && pixels[16] < 0.5, "{pixels:?}");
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

/// A box `x`, `y`, `width` and `height` in `gray`.
fn gray_box([x, y, width, height]: [f32; 4], gray: f32) -> Paint {
    Paint::Box {
        bounds: Bounds {
            origin: point(px(x), px(y)),
            size: size(px(width), px(height)),
        },
        radius: px(0.),
        color: Hsla::from(Rgba {
            r: gray,
            g: gray,
            b: gray,
            a: 1.0,
        }),
    }
}

/// A quarter turn the other way to a clock's about `x`, `y`.
fn quarter_turn([x, y]: [f32; 2]) -> Projection {
    Projection {
        matrix: [[0.0, 1.0, x - y], [-1.0, 0.0, x + y], [0.0, 0.0, 1.0]],
        ..Projection::IDENTITY
    }
}

/// Gray pixels `width` across and `TEXT_HEIGHT` down, so what's drawn
/// into them is drawn at the size it's laid out at, black.
fn tall_gray(width: usize) -> Gray {
    Gray {
        width,
        pixels: vec![0.0; width * TEXT_HEIGHT as usize],
    }
}

/// Which of `gray`'s pixels are more than half covered, as left, top,
/// right and bottom, past the last.
fn more_than_half(gray: &Gray) -> Option<[usize; 4]> {
    let mut found: Option<[usize; 4]> = None;
    for (at, pixel) in gray.pixels.iter().enumerate() {
        if *pixel > 0.5 {
            let (x, y) = (at % gray.width, at / gray.width);
            found = Some(found.map_or([x, y, x + 1, y + 1], |[l, t, r, b]| {
                [l.min(x), t.min(y), r.max(x + 1), b.max(y + 1)]
            }));
        }
    }
    found
}

#[gpui::test]
fn a_turned_paint_is_drawn_apart_then_warped_where_it_shows(cx: &mut gpui::TestAppContext) {
    let text_system = cx.update(|cx| cx.text_system().clone());
    let turned = |at: [f32; 2], paints: Vec<Paint>| {
        let mut target = tall_gray(32);
        let paint = Paint::Turned {
            projection: quarter_turn(at),
            paints,
        };
        draw_text(&mut target, &[paint], &text_system);
        target
    };
    // A box 10 across and 4 down, turned to be 4 across and 10 up.
    let target = turned([10.0, 10.0], vec![gray_box([10.0, 10.0, 10.0, 4.0], 1.0)]);
    assert_eq!(more_than_half(&target), Some([10, 0, 14, 10]));
    let whole = target.pixels.iter().filter(|pixel| **pixel > 0.999).count();
    assert_eq!(whole, 40);
    // From off the target, onto it, clipped where it's drawn apart.
    let target = turned([0.0, 10.0], vec![gray_box([-10.0, 10.0, 10.0, 4.0], 1.0)]);
    assert_eq!(more_than_half(&target), Some([0, 10, 4, 20]));
    let clipped = Paint::Clipped {
        bounds: Bounds {
            origin: point(px(-5.0), px(0.0)),
            size: size(px(20.0), px(20.0)),
        },
        inverse: false,
        paints: vec![gray_box([-10.0, 10.0, 10.0, 4.0], 1.0)],
    };
    let target = turned([0.0, 10.0], vec![clipped]);
    assert_eq!(more_than_half(&target), Some([0, 10, 4, 15]));
    // Nothing of it where it'd be in front of its floor, and so all of it
    // with a floor past its own.
    for (floor, shown) in [(2.0, None), (0.5, Some([2, 2, 6, 6]))] {
        let mut target = tall_gray(8);
        let paint = Paint::Turned {
            projection: Projection {
                floor,
                ..Projection::IDENTITY
            },
            paints: vec![gray_box([2.0, 2.0, 4.0, 4.0], 1.0)],
        };
        draw_text(&mut target, &[paint], &text_system);
        assert_eq!(more_than_half(&target), shown);
    }
}

#[gpui::test]
fn a_turned_paint_is_drawn_apart_as_far_as_what_shows_of_it_reaches(cx: &mut gpui::TestAppContext) {
    let text_system = cx.update(|cx| cx.text_system().clone());
    let turned = |mut target: Gray, projection: Projection, gray: Paint| {
        let paint = Paint::Turned {
            projection,
            paints: vec![gray],
        };
        draw_text(&mut target, &[paint], &text_system);
        target
    };
    let through = |matrix| Projection {
        matrix,
        ..Projection::IDENTITY
    };
    let square = || gray_box([15.0, 15.0, 30.0, 30.0], 1.0);
    // Four times as big about a point past the target's right, from past
    // its right, each pixel across a row read from as much of it.
    let bigger = [[4.0, 0.0, -120.0], [0.0, 4.0, 0.0], [0.0, 0.0, 1.0]];
    let target = turned(tall_gray(8), through(bigger), square());
    assert_eq!(more_than_half(&target), Some([0, 60, 8, 180]));
    for row in target.pixels.chunks(8) {
        assert_eq!(row[0], row[7], "{row:?}");
    }
    // Slanted onto a target a pixel wide, from a strip across the box.
    let slanted = [[0.25, 0.25, -10.0], [0.0, 0.25, 30.0], [0.0, 0.0, 1.0]];
    let target = turned(tall_gray(1), through(slanted), square());
    assert_eq!(more_than_half(&target), Some([0, 34, 1, 37]));
    // A hundredth as big: no more drawn apart than four of the target,
    // about what shows in its middle.
    let smaller = [[0.01, 0.0, 0.0], [0.0, 0.01, 0.0], [0.0, 0.0, 1.0]];
    let huge = gray_box([0.0, 0.0, 10000.0, 1000.0], 1.0);
    let target = turned(tall_gray(100), through(smaller), huge);
    assert_eq!(more_than_half(&target), Some([47, 5, 53, 10]));
    // Leaning away until it's behind the eye: all of what's in front of
    // it, as far as it shows.
    let leaning = Projection {
        matrix: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [-0.1, 0.0, 1.0]],
        floor: 0.05,
        stretch: 1.0,
    };
    let target = turned(
        tall_gray(64),
        leaning,
        gray_box([0.0, 0.0, 20.0, 10.0], 1.0),
    );
    let [left, top, right, bottom] = more_than_half(&target).unwrap();
    assert_eq!([left, top, right], [0, 0, 64]);
    assert!(bottom > 70, "{bottom}");
    // In perspective as far off at any scale.
    let toward = through([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.01, 0.0, 1.0]]);
    let scaled = |scale: usize| {
        let gray = Gray {
            width: 64 * scale,
            pixels: vec![0.0; 64 * scale * TEXT_HEIGHT as usize * scale],
        };
        let target = turned(gray, toward, gray_box([20.0, 4.0, 40.0, 8.0], 1.0));
        more_than_half(&target).unwrap()
    };
    let (once, twice) = (scaled(1), scaled(2));
    for (once, twice) in once.into_iter().zip(twice) {
        assert!(twice.abs_diff(once * 2) <= 1, "{once} {twice}");
    }
}

/// Each signal laid over its pixels, one channel of it, and how much.
#[derive(Default)]
struct Laid(Vec<(f32, f32)>);

impl Target for Laid {
    fn size(&self) -> (usize, usize) {
        (32, TEXT_HEIGHT as usize)
    }

    fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        srgb
    }

    fn blend(&mut self, _: usize, _: usize, signal: [f32; 3], alpha: f32) {
        self.0.push((signal[0], alpha));
    }
}

#[gpui::test]
fn a_turned_shape_is_laid_where_it_shows_in_its_own_colors(cx: &mut gpui::TestAppContext) {
    let text_system = cx.update(|cx| cx.text_system().clone());
    // Two boxes side by side, an eighth of a turn over: only their own
    // two grays laid, however their edges are warped, and where they're
    // turned to, past where they'd be.
    let eighth = std::f32::consts::FRAC_1_SQRT_2;
    let turned = Paint::Turned {
        projection: Projection {
            matrix: [
                [eighth, eighth, 0.0],
                [-eighth, eighth, 16.0],
                [0.0, 0.0, 1.0],
            ],
            ..Projection::IDENTITY
        },
        paints: vec![
            gray_box([2.0, 2.0, 6.0, 6.0], 0.25),
            gray_box([8.0, 2.0, 6.0, 6.0], 0.75),
        ],
    };
    let shape = Paint::Shape {
        paints: vec![turned],
        grown: [0.0; 2],
        cut: Vec::new(),
    };
    let mut laid = Laid::default();
    draw_text(&mut laid, &[shape], &text_system);
    let mut grays: Vec<f32> = laid.0.iter().map(|(gray, _)| *gray).collect();
    grays.sort_by(f32::total_cmp);
    grays.dedup();
    assert_eq!(grays, [0.25, 0.75]);
    let partly = laid.0.iter().filter(|(_, alpha)| *alpha < 0.99).count();
    assert!(partly > 10, "{partly}");
    let whole = laid.0.iter().filter(|(_, alpha)| *alpha >= 0.99).count();
    assert!(whole > 30, "{whole}");
    // Each pixel the most of what's over it, and read between pixels in
    // the color of what most of it is: a box half see-through over one
    // that's not passed over, where an opaque box and one half see-through
    // beside it are read seven tenths from the second, its, and where two
    // opaque ones meet, the one read nearer.
    let shaped = |paints: Vec<Paint>, across: f32| {
        let turned = Paint::Turned {
            projection: Projection {
                matrix: [[1.0, 0.0, across], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
                ..Projection::IDENTITY
            },
            paints,
        };
        let shape = Paint::Shape {
            paints: vec![turned],
            grown: [0.0; 2],
            cut: Vec::new(),
        };
        let mut laid = Laid::default();
        draw_text(&mut laid, &[shape], &text_system);
        laid.0
    };
    let half = |[x, y, width, height]: [f32; 4]| Paint::Box {
        bounds: Bounds {
            origin: point(px(x), px(y)),
            size: size(px(width), px(height)),
        },
        radius: px(0.),
        color: Hsla::from(Rgba {
            r: 0.75,
            g: 0.75,
            b: 0.75,
            a: 0.5,
        }),
    };
    let over = shaped(
        vec![
            gray_box([2.0, 2.0, 6.0, 6.0], 0.25),
            half([2.0, 2.0, 6.0, 6.0]),
        ],
        0.0,
    );
    assert!(
        over.iter()
            .all(|&(gray, alpha)| gray == 0.25 && alpha > 0.999),
        "{over:?}"
    );
    let beside = shaped(
        vec![
            gray_box([2.0, 2.0, 6.0, 6.0], 0.25),
            half([8.0, 2.0, 6.0, 6.0]),
        ],
        0.3,
    );
    let read: Vec<f32> = beside
        .iter()
        .filter(|(_, alpha)| (alpha - 0.65).abs() < 1e-3)
        .map(|(gray, _)| *gray)
        .collect();
    assert_eq!(read, [0.75; 6], "{beside:?}");
    // And where two opaque ones meet, read three tenths past the first's
    // last pixel, the first's: six of its pixels to a row, five of the
    // other's.
    let meeting = shaped(
        vec![
            gray_box([2.0, 2.0, 6.0, 6.0], 0.25),
            gray_box([8.0, 2.0, 6.0, 6.0], 0.75),
        ],
        0.7,
    );
    let opaque = |gray: f32| {
        meeting
            .iter()
            .filter(|&&(read, alpha)| read == gray && alpha > 0.999)
            .count()
    };
    assert_eq!([opaque(0.25), opaque(0.75)], [36, 30], "{meeting:?}");
}

#[test]
fn a_stretched_glyph_is_drawn_as_much_wider_about_its_origin() {
    // Any glyph, as only its color is read, white.
    let mut cx = gpui::TestAppContext::with_native_text();
    let glyph = cx.add_empty_window().update(|window, _| {
        let run = gpui::TextRun {
            len: 1,
            font: gpui::font("Helvetica"),
            color: Hsla::white(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let rows = window
            .text_system()
            .shape_text("H".into(), px(20.), &[run], None, None)
            .unwrap();
        rows[0]
            .glyphs(point(px(0.), px(0.)), px(20.), gpui::TextAlign::Left, None)
            .remove(0)
    });
    // A raster of two opaque pixels, ten past its origin: twice as wide,
    // twenty past it, read between them.
    let raster = GlyphRaster {
        origin: point(gpui::DevicePixels(0), gpui::DevicePixels(0)),
        size: size(gpui::DevicePixels(2), gpui::DevicePixels(1)),
        bytes: vec![255; 2],
    };
    let mut target = Gray {
        width: 32,
        pixels: vec![0.0; 32],
    };
    draw_stretched(&mut target, (10, 0), &raster, (&glyph, false), (0.0, 2.0));
    let mut expected = [0.0; 32];
    expected[20..24].copy_from_slice(&[0.75, 1.0, 1.0, 0.75]);
    assert_eq!(target.pixels, expected);
}

/// One pixel of each channel in `width`, `at`.
fn impulse(width: usize, at: usize) -> Vec<[f32; 4]> {
    let mut line = vec![[0.0; 4]; width];
    line[at] = [1.0; 4];
    line
}

#[test]
fn a_kernel_spreads_a_pixel_by_its_weights_as_far_apart_as_its_taps() {
    let mut weights = [0.0; gpui::BLUR_TAPS + 1];
    weights[..3].copy_from_slice(&[0.4, 0.2, 0.1]);
    let kernel = BlurKernel {
        weights,
        taps: 2,
        spacing: 3,
    };
    let mut blurred = Vec::new();
    convolved(&impulse(15, 7), &mut blurred, &kernel);
    let mut expected = [0.0; 15];
    for (at, weight) in [(1, 0.1), (4, 0.2), (7, 0.4), (10, 0.2), (13, 0.1)] {
        expected[at] = weight;
    }
    assert_eq!(
        blurred.iter().map(|pixel| pixel[2]).collect::<Vec<_>>(),
        expected
    );
    // Nothing past its ends: what's past them is gone.
    convolved(&impulse(15, 2), &mut blurred, &kernel);
    let kept: f32 = blurred.iter().map(|pixel| pixel[0]).sum();
    assert!((kept - 0.7).abs() < 1e-6, "{kept}");
}

/// A white box blurred as `blur` says on a black target `width` wide and
/// `TEXT_HEIGHT` tall, a pixel to each of the box's.
fn blurred_box(width: usize, bounds: [f32; 4], blur: Blur) -> Gray {
    let mut target = tall_gray(width);
    let paint = Paint::Blurred {
        blur,
        paints: vec![gray_box(bounds, 1.0)],
    };
    let cx = gpui::TestAppContext::single();
    let text_system = cx.update(|cx| cx.text_system().clone());
    draw_text(&mut target, &[paint], &text_system);
    cx.quit();
    target
}

/// Where `gray` isn't black, left, top, right and bottom.
fn shown(gray: &Gray) -> Option<[usize; 4]> {
    let mut found: Option<[usize; 4]> = None;
    for (at, _) in (gray.pixels.iter().enumerate()).filter(|(_, pixel)| **pixel > 0.0) {
        let (x, y) = (at % gray.width, at / gray.width);
        found = Some(found.map_or([x, y, x + 1, y + 1], |[l, t, r, b]| {
            [l.min(x), t.min(y), r.max(x + 1), b.max(y + 1)]
        }));
    }
    found
}

#[test]
fn a_blurred_box_keeps_what_it_covered_spread_as_far_as_its_blur_reaches() {
    let blur = Blur {
        sigma: [2.0, 1.0],
        passes: 2,
    };
    let target = blurred_box(100, [40.0, 300.0, 20.0, 20.0], blur);
    // Six and two pixels for the Gaussian, two for the passes.
    assert_eq!(shown(&target), Some([32, 295, 68, 325]));
    let mass: f32 = target.pixels.iter().sum();
    assert!((mass - 400.0).abs() < 1e-2, "{mass}");
    assert!(target.pixels.iter().all(|pixel| *pixel <= 1.0));
    let at = |x: usize, y: usize| target.pixels[y * 100 + x];
    assert!((at(50, 310) - 1.0).abs() < 1e-4, "{}", at(50, 310));
    assert!(at(39, 310) > 0.1 && at(39, 310) < 0.5, "{}", at(39, 310));
    assert!(at(50, 299) > 0.1 && at(50, 299) < 0.5, "{}", at(50, 299));
    // Unblurred, a blur of nothing.
    let unblurred = blurred_box(100, [40.0, 300.0, 20.0, 20.0], Blur::default());
    assert_eq!(shown(&unblurred), Some([40, 300, 60, 320]));
    assert_eq!(unblurred.pixels.iter().sum::<f32>(), 400.0);
}

#[test]
fn a_wide_blur_spreads_a_box_about_as_a_gaussian_does() {
    let sigma = 24.0_f64;
    let blur = Blur {
        sigma: [sigma as f32, 0.0],
        passes: 0,
    };
    let target = blurred_box(256, [110.0, 300.0, 36.0, 16.0], blur);
    let row = &target.pixels[310 * 256..311 * 256];
    for (x, pixel) in row.iter().enumerate() {
        let from = |at: f64| (-(at * at) / (2.0 * sigma * sigma)).exp();
        let sum: f64 = (-400..=400).map(|at| from(f64::from(at))).sum();
        let expected: f64 = (110..146)
            .map(|at| from(f64::from(at - x as i32)))
            .sum::<f64>()
            / sum;
        // A pixel more past three deviations, for the box its taps are.
        if x.abs_diff(128) > 18 + 73 {
            assert_eq!(*pixel, 0.0, "{x}");
        } else {
            assert!(
                (f64::from(*pixel) - expected).abs() < 2e-3,
                "{x}: {pixel}, not {expected}"
            );
        }
    }
}

#[test]
fn passes_reach_as_far_as_libass_pads_them_and_what_they_spread_further_is_gone() {
    let blurred = |passes: u8| {
        let blur = Blur {
            sigma: [0.0; 2],
            passes,
        };
        let target = blurred_box(100, [40.0, 300.0, 20.0, 20.0], blur);
        (shown(&target), target.pixels.iter().sum::<f32>())
    };
    let (three, mass) = blurred(3);
    assert_eq!(three, Some([37, 297, 63, 323]));
    assert!((mass - 400.0).abs() < 1e-2, "{mass}");
    for (passes, reach) in [(5, 4), (7, 4), (8, 5), (12, 5)] {
        let (shown, mass) = blurred(passes);
        assert_eq!(
            shown,
            Some([40 - reach, 300 - reach, 60 + reach, 320 + reach]),
            "{passes}"
        );
        assert!(mass < 400.0 - 0.05, "{passes}: {mass}");
    }
}

#[test]
fn a_box_past_a_targets_edge_is_blurred_onto_it_from_as_far_past_it_as_reaches() {
    let blur = Blur {
        sigma: [2.0, 2.0],
        passes: 1,
    };
    // Past its left, right and bottom, against one 30 pixels within, as
    // far onto it as it shows.
    let bottom = TEXT_HEIGHT as usize;
    for (past, within, (xs, ys), [dx, dy]) in [
        ([-10.0, 300.0], [20.0, 300.0], (0..20, 290..330), [30, 0]),
        ([90.0, 300.0], [60.0, 300.0], (80..100, 290..330), [-30, 0]),
        (
            [40.0, 710.0],
            [40.0, 680.0],
            (30..70, 700..bottom),
            [0, -30],
        ),
    ] {
        let past = blurred_box(100, [past[0], past[1], 20.0, 20.0], blur);
        let within = blurred_box(100, [within[0], within[1], 20.0, 20.0], blur);
        for y in ys {
            for x in xs.clone() {
                let moved = (y as isize + dy) as usize * 100 + (x as isize + dx) as usize;
                let (past, within) = (past.pixels[y * 100 + x], within.pixels[moved]);
                assert!(
                    (past - within).abs() < 1e-6,
                    "({x}, {y}): {past}, not {within}"
                );
            }
        }
    }
    // A target's scale scales its blur: half as tall, half as far.
    let mut half = Gray {
        width: 100,
        pixels: vec![0.0; 100 * 360],
    };
    let paint = Paint::Blurred {
        blur,
        paints: vec![gray_box([40.0, 300.0, 40.0, 40.0], 1.0)],
    };
    let cx = gpui::TestAppContext::single();
    let text_system = cx.update(|cx| cx.text_system().clone());
    draw_text(&mut half, &[paint], &text_system);
    cx.quit();
    assert_eq!(shown(&half), Some([16, 146, 44, 174]));
}
