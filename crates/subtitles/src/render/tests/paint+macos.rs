use super::*;

#[test]
fn gpus_clip_shapes_cover_pixels_as_screenshots_do() {
    use gpui::{Background, DevicePixels, Hsla};

    // A slanted triangle with a hole the other way round, and a square
    // partly over both the same way round, at no whole pixels.
    let mut edges = closed(&[[1.5, 0.5], [14.2, 3.7], [4.4, 15.1]]);
    edges.extend(closed(&[[4.0, 4.0], [5.0, 9.0], [9.5, 5.25]]));
    edges.extend(closed(&[
        [6.3, 6.3],
        [11.6, 6.3],
        [11.6, 11.6],
        [6.3, 11.6],
    ]));
    let on_screen: Vec<_> = edges
        .iter()
        .map(|[from, to]| [point(px(from[0]), px(from[1])), point(px(to[0]), px(to[1]))])
        .collect();
    // Each in white over all of it: a box, a glyph and an image.
    let all = bounds(0.0, 0.0, 16.0, 16.0);
    let quad = [(all, Background::from(Hsla::white()))];
    let drawn = [
        (&quad[..], &[][..]),
        (&[][..], &[(all, false)][..]),
        (&[][..], &[(all, true)][..]),
    ];
    for ((quads, sprites), inverse) in drawn
        .iter()
        .flat_map(|drawn| [(drawn, false), (drawn, true)])
    {
        let pixels = gpui::render_offscreen_clipped(
            size(DevicePixels(16), DevicePixels(16)),
            quads,
            sprites,
            &[(&on_screen, inverse)],
        );
        let mut partly = 0;
        for (at, [.., alpha]) in pixels.iter().enumerate() {
            let (x, y) = ((at % 16) as f32, (at / 16) as f32);
            let covered = crate::ass::coverage(&edges, x, y);
            let expected = if inverse { 1.0 - covered } else { covered };
            assert!(
                (alpha - expected).abs() < 2e-3,
                "{x}, {y}: {alpha} not {expected}"
            );
            partly += usize::from(covered > 0.01 && covered < 0.99);
        }
        assert!(partly > 20, "{partly} partly covered");
    }
}

/// A shape of many edges, many rows tall, starting partway down a pixel
/// or at its top: the GPU goes by the edges each pixel's band of rows
/// crosses, and covers each pixel as all of them do.
#[test]
fn gpus_many_edged_shapes_cover_pixels_as_screenshots_do() {
    use gpui::{Background, DevicePixels, Hsla};

    // A polygon from its top: its first corner straight above its middle.
    let polygon = |[x, y]: [f32; 2], radius: f32, sides: usize, way: f32| -> Vec<[f32; 2]> {
        (0..sides)
            .map(|side| {
                let angle = way * std::f32::consts::TAU * side as f32 / sides as f32
                    - std::f32::consts::FRAC_PI_2;
                [x + radius * angle.cos(), y + radius * angle.sin()]
            })
            .collect()
    };
    let quad = [(
        bounds(0.0, 0.0, 40.0, 40.0),
        Background::from(Hsla::white()),
    )];
    // Rings, of 61 sides around 37 the other way round: from 2.6 down to
    // 36.8, and from 2 down to 37.
    for (middle, radius) in [([20.3, 19.7], 17.1), ([20.5, 19.5], 17.5)] {
        let mut edges = closed(&polygon(middle, radius, 61, 1.0));
        edges.extend(closed(&polygon(middle, 7.2, 37, -1.0)));
        let on_screen: Vec<_> = edges
            .iter()
            .map(|[from, to]| [point(px(from[0]), px(from[1])), point(px(to[0]), px(to[1]))])
            .collect();
        let pixels = gpui::render_offscreen_clipped(
            size(DevicePixels(40), DevicePixels(40)),
            &quad,
            &[],
            &[(&on_screen, false)],
        );
        let mut partly = 0;
        for (at, [.., alpha]) in pixels.iter().enumerate() {
            let (x, y) = ((at % 40) as f32, (at / 40) as f32);
            let covered = crate::ass::coverage(&edges, x, y);
            assert!(
                (alpha - covered).abs() < 2e-3,
                "{middle:?}: {x}, {y}: {alpha} not {covered}"
            );
            partly += usize::from(covered > 0.01 && covered < 0.99);
        }
        assert!(partly > 100, "{middle:?}: {partly} partly covered");
    }
}

#[test]
fn gpus_shapes_within_shapes_cover_pixels_as_much_as_both_do() {
    use gpui::{Background, DevicePixels, Hsla};

    // A slanted triangle within a slanted square, each either way.
    let inner = closed(&[[1.5, 0.5], [14.2, 3.7], [4.4, 15.1]]);
    let outer = closed(&[[8.0, 0.3], [15.7, 8.0], [8.0, 15.7], [0.3, 8.0]]);
    let on_screen = |edges: &[crate::ass::Edge]| -> Vec<_> {
        edges
            .iter()
            .map(|[from, to]| [point(px(from[0]), px(from[1])), point(px(to[0]), px(to[1]))])
            .collect()
    };
    let (inner_on_screen, outer_on_screen) = (on_screen(&inner), on_screen(&outer));
    let quad = [(
        bounds(0.0, 0.0, 16.0, 16.0),
        Background::from(Hsla::white()),
    )];
    let ways = [(false, false), (true, false), (false, true), (true, true)];
    for (inner_inverse, outer_inverse) in ways {
        let pixels = gpui::render_offscreen_clipped(
            size(DevicePixels(16), DevicePixels(16)),
            &quad,
            &[],
            &[
                (&outer_on_screen, outer_inverse),
                (&inner_on_screen, inner_inverse),
            ],
        );
        let shown = |edges: &[crate::ass::Edge], inverse: bool, x: f32, y: f32| {
            let covered = crate::ass::coverage(edges, x, y);
            if inverse { 1.0 - covered } else { covered }
        };
        let mut partly = 0;
        for (at, [.., alpha]) in pixels.iter().enumerate() {
            let (x, y) = ((at % 16) as f32, (at / 16) as f32);
            let expected = shown(&inner, inner_inverse, x, y) * shown(&outer, outer_inverse, x, y);
            assert!(
                (alpha - expected).abs() < 2e-3,
                "{x}, {y}: {alpha} not {expected}"
            );
            partly += usize::from(expected > 0.01 && expected < 0.99);
        }
        assert!(partly > 10, "{partly} partly shown");
    }
}

#[test]
fn gpus_glyphs_and_images_show_through_a_projection_where_it_maps_them() {
    use gpui::DevicePixels;

    // Turned, slanted and seen in perspective.
    let projection = Projection {
        matrix: [[0.9, -0.3, 14.0], [0.25, 0.8, 4.0], [0.004, -0.002, 1.0]],
        floor: 0.1,
        stretch: 1.0,
    };
    let m = projection.matrix.map(|row| row.map(f64::from));
    let cofactor = |row: usize, column: usize| {
        let (r0, r1, c0, c1) = (
            (row + 1) % 3,
            (row + 2) % 3,
            (column + 1) % 3,
            (column + 2) % 3,
        );
        m[r0][c0] * m[r1][c1] - m[r0][c1] * m[r1][c0]
    };
    let det: f64 = (0..3)
        .map(|column| m[0][column] * cofactor(0, column))
        .sum();
    let inverse: [[f64; 3]; 3] =
        std::array::from_fn(|row| std::array::from_fn(|column| cofactor(column, row) / det));
    // A sprite 40 texels across fading in from its left texels to its
    // right, as each pixel shows it from where it's mapped from.
    let (left, top, width, height) = (12.0, 16.0, 40.0, 24.0);
    let texel = |at: i64| (at.clamp(0, 39) * 255 / 39) as f64 / 255.0;
    let ramp = |u: f64| {
        let at = u - 0.5;
        let (texels, part) = (at.floor() as i64, at - at.floor());
        texel(texels) * (1.0 - part) + texel(texels + 1) * part
    };
    let sprite = bounds(left, top, left + width, top + height);
    for image in [false, true] {
        let pixels = gpui::render_offscreen_projected(
            size(DevicePixels(64), DevicePixels(64)),
            &[(sprite, image)],
            projection,
        );
        let mut inside = 0;
        for (at, [.., alpha]) in pixels.iter().enumerate() {
            let (x, y) = ((at % 64) as f64 + 0.5, (at / 64) as f64 + 0.5);
            let [across, down, w] = inverse.map(|row| row[0] * x + row[1] * y + row[2]);
            let (u, v) = (across / w - f64::from(left), down / w - f64::from(top));
            let alpha = f64::from(*alpha);
            if u > 1.0 && u < 39.0 && v > 1.0 && v < 23.0 {
                let expected = ramp(u);
                assert!(
                    (alpha - expected).abs() < 3e-3,
                    "{image} {x}, {y}: {alpha} not {expected}"
                );
                inside += 1;
            } else if u < -0.5 || u > 40.5 || v < -0.5 || v > 24.5 {
                assert!(alpha < 1e-3, "{image} {x}, {y}: {alpha} past it");
            }
        }
        assert!(inside > 400, "{inside}");
    }
}

/// Pixels of one channel, recording what's blended into them.
struct Gray {
    width: usize,
    pixels: Vec<f32>,
}

impl crate::render::raster::Target for Gray {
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
fn gpus_blur_spreads_a_box_as_the_rasterizers_does_laid_within_a_clip() {
    use crate::render::raster::{Paint, draw_text};
    use gpui::{Background, Blur, DevicePixels, Hsla};

    // A target as tall as the rasterizer's units, so a pixel is one.
    let (width, height) = (96, crate::render::theme::LAYOUT_HEIGHT as usize);
    let quad = bounds(30.0, 300.0, 62.0, 316.0);
    let cx = TestAppContext::single();
    let text_system = cx.update(|cx| cx.text_system().clone());
    let rastered = |blur: Blur| {
        let mut gray = Gray {
            width,
            pixels: vec![0.0; width * height],
        };
        let paint = Paint::Blurred {
            blur,
            paints: vec![Paint::Box {
                bounds: quad,
                radius: px(0.),
                color: Hsla::white(),
            }],
        };
        draw_text(&mut gray, &[paint], &text_system);
        gray.pixels
    };
    let triangle = closed(&[[20.0, 290.0], [80.0, 300.0], [40.0, 330.0]]);
    let on_screen: Vec<_> = (triangle.iter())
        .map(|[from, to]| [point(px(from[0]), px(from[1])), point(px(to[0]), px(to[1]))])
        .collect();
    let clipped = [(&on_screen[..], true)];
    let blurs = [([2.5, 1.5], 0), ([0.0, 0.0], 2), ([3.0, 0.4], 3)];
    for (sigma, passes) in blurs {
        let blur = Blur { sigma, passes };
        let expected = rastered(blur);
        // Unclipped, then clipped to outside the triangle.
        for shapes in [&clipped[..0], &clipped[..]] {
            let pixels = gpui::render_offscreen_blurred(
                size(DevicePixels(width as i32), DevicePixels(height as i32)),
                &[(quad, Background::from(Hsla::white()))],
                &[],
                shapes,
                blur,
            );
            let mut spread = 0;
            for (at, ([.., alpha], expected)) in pixels.iter().zip(&expected).enumerate() {
                let (x, y) = ((at % width) as f32, (at / width) as f32);
                let shown = match shapes {
                    [] => 1.0,
                    _ => 1.0 - crate::ass::coverage(&triangle, x, y),
                };
                let expected = expected * shown;
                assert!(
                    (alpha - expected).abs() < 3e-3,
                    "{blur:?} {x}, {y}: {alpha} not {expected}"
                );
                spread += usize::from(expected > 0.01 && expected < 0.99);
            }
            assert!(spread > 50, "{blur:?}: {spread} spread");
        }
    }
    cx.quit();
}

#[test]
fn gpus_wide_blur_spreads_a_box_as_the_rasterizers_does() {
    use crate::render::raster::{Paint, draw_text};
    use gpui::{Background, Blur, DevicePixels, Hsla};

    let (width, height) = (256, crate::render::theme::LAYOUT_HEIGHT as usize);
    let quad = bounds(110.0, 300.0, 146.0, 316.0);
    // Past 64 taps each way across: a box, then taps three apart.
    let blur = Blur {
        sigma: [24.0, 1.0],
        passes: 1,
    };
    let cx = TestAppContext::single();
    let text_system = cx.update(|cx| cx.text_system().clone());
    let mut gray = Gray {
        width,
        pixels: vec![0.0; width * height],
    };
    let paint = Paint::Blurred {
        blur,
        paints: vec![Paint::Box {
            bounds: quad,
            radius: px(0.),
            color: Hsla::white(),
        }],
    };
    draw_text(&mut gray, &[paint], &text_system);
    cx.quit();
    let pixels = gpui::render_offscreen_blurred(
        size(DevicePixels(width as i32), DevicePixels(height as i32)),
        &[(quad, Background::from(Hsla::white()))],
        &[],
        &[],
        blur,
    );
    let (mut mass, mut expected_mass) = (0.0, 0.0);
    for (at, ([.., alpha], expected)) in pixels.iter().zip(&gray.pixels).enumerate() {
        let (x, y) = (at % width, at / width);
        assert!(
            (alpha - expected).abs() < 3e-3,
            "{x}, {y}: {alpha} not {expected}"
        );
        mass += alpha;
        expected_mass += expected;
    }
    // In half floats, a pass at a time.
    assert!(
        (mass / expected_mass - 1.0).abs() < 2e-3,
        "{mass}, {expected_mass}"
    );
    assert!((mass - 36.0 * 16.0).abs() < 1.0, "{mass}");
}

/// How wide `shaped_boxes` draws, and how tall: as tall as the
/// rasterizer's units, so a pixel is one.
const SHAPED: (usize, usize) = (160, crate::render::theme::LAYOUT_HEIGHT as usize);

/// Two boxes a gap apart, the first cut out in its middle, and two half
/// see-through that overlap, drawn as one shape grown `grown` and blurred
/// as `blur` says: each pixel's alpha on the GPU, its color premultiplied,
/// and the rasterizer's.
fn shaped_boxes(grown: [f32; 2], blur: gpui::Blur) -> (Vec<f32>, Vec<f32>) {
    use crate::render::raster::{Paint, draw_text};
    use gpui::{Background, Blur, DevicePixels, Hsla};

    let (width, height) = SHAPED;
    let half = Hsla::white().opacity(0.5);
    let boxes = [
        (bounds(30.0, 300.0, 70.0, 316.0), Hsla::white()),
        (bounds(74.0, 296.0, 100.0, 322.0), Hsla::white()),
        (bounds(106.0, 300.0, 120.0, 312.0), half),
        (bounds(114.0, 306.0, 128.0, 318.0), half),
    ];
    let cuts = [(bounds(40.0, 304.0, 60.0, 312.0), Hsla::white())];
    let cx = TestAppContext::single();
    let text_system = cx.update(|cx| cx.text_system().clone());
    let mut gray = Gray {
        width,
        pixels: vec![0.0; width * height],
    };
    let paint = |(bounds, color)| Paint::Box {
        bounds,
        radius: px(0.),
        color,
    };
    let shape = Paint::Shape {
        paints: boxes.map(paint).into(),
        grown,
        cut: cuts.map(paint).into(),
    };
    let paint = if blur == Blur::default() {
        shape
    } else {
        Paint::Blurred {
            blur,
            paints: vec![shape],
        }
    };
    draw_text(&mut gray, &[paint], &text_system);
    cx.quit();
    let quad = |(bounds, color)| (bounds, Background::from(color));
    let pixels = gpui::render_offscreen_shaped(
        size(DevicePixels(width as i32), DevicePixels(height as i32)),
        &boxes.map(quad),
        &[],
        &[],
        (grown, &cuts.map(quad)),
        blur,
    );
    for [r, g, b, alpha] in &pixels {
        assert!(
            [r, g, b]
                .iter()
                .all(|channel| (*channel - alpha).abs() < 3e-3)
        );
    }
    let alphas = pixels.iter().map(|[.., alpha]| *alpha).collect();
    (alphas, gray.pixels)
}

/// `pixels`' at `x`, `y`, `SHAPED` wide.
fn shaped_at(pixels: &[f32], x: usize, y: usize) -> f32 {
    pixels[y * SHAPED.0 + x]
}

#[test]
fn gpus_shape_is_grown_in_a_pass_cut_out_and_blurred_as_the_rasterizers_is() {
    use gpui::Blur;

    let blur = Blur {
        sigma: [1.5, 1.0],
        passes: 0,
    };
    let grown = [
        ([3.0, 2.0], Blur::default()),
        ([5.5, 1.5], Blur::default()),
        ([2.5, 4.0], blur),
    ];
    for (grown, blur) in grown {
        let (pixels, expected) = shaped_boxes(grown, blur);
        // Within the rasterizer's 8 bits a level, and a half float's
        // rounding.
        for (at, (alpha, expected)) in pixels.iter().zip(&expected).enumerate() {
            let (x, y) = (at % SHAPED.0, at / SHAPED.0);
            assert!(
                (alpha - expected).abs() < 2.0 / 255.0,
                "{grown:?} {blur:?} {x}, {y}: {alpha} not {expected}"
            );
        }
        // Cut out in the middle of the first, the gap grown over, the
        // most of the half see-through ones where they overlap.
        if blur == Blur::default() {
            assert!(shaped_at(&pixels, 50, 308) < 1e-3, "{grown:?}");
            assert!(shaped_at(&pixels, 72, 308) > 0.999, "{grown:?}");
            assert!(
                (shaped_at(&pixels, 117, 309) - 0.5).abs() < 3e-3,
                "{grown:?}"
            );
        }
    }
}

#[test]
fn gpus_shape_grown_in_passes_is_the_rasterizers_but_where_its_edges_soften() {
    let (width, height) = SHAPED;
    for grown in [[12.0, 3.0], [20.0, 9.0]] {
        let (pixels, expected) = shaped_boxes(grown, gpui::Blur::default());
        let (mass, expected_mass) = (pixels.iter().sum::<f32>(), expected.iter().sum::<f32>());
        assert!(
            (mass / expected_mass - 1.0).abs() < 0.03,
            "{grown:?}: {mass}, {expected_mass}"
        );
        for (at, (alpha, expected_alpha)) in pixels.iter().zip(&expected).enumerate() {
            let (x, y) = (at % width, at / width);
            let (mut least, mut most) = (1.0f32, 0.0f32);
            for y in y.saturating_sub(2)..=(y + 2).min(height - 1) {
                for x in x.saturating_sub(2)..=(x + 2).min(width - 1) {
                    least = least.min(shaped_at(&expected, x, y));
                    most = most.max(shaped_at(&expected, x, y));
                }
            }
            assert!(
                (alpha - expected_alpha).abs() < 2.0 / 255.0 || most - least > 0.01,
                "{grown:?} {x}, {y}: {alpha} not {expected_alpha}"
            );
        }
        assert!(shaped_at(&pixels, 50, 308) < 1e-3, "{grown:?}");
    }
}
