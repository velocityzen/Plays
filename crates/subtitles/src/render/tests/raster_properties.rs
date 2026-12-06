use gpui::{point, px, size};
use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Pixels that note every blend, checking it's on them and of a signal
/// and alpha in range.
struct Recorder {
    width: usize,
    height: usize,
    blends: Vec<(usize, usize, f32)>,
}

impl Recorder {
    fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            blends: Vec::new(),
        }
    }
}

impl Target for Recorder {
    fn size(&self) -> (usize, usize) {
        (self.width, self.height)
    }

    fn signal(&self, srgb: [f32; 3]) -> [f32; 3] {
        srgb
    }

    fn blend(&mut self, x: usize, y: usize, signal: [f32; 3], alpha: f32) {
        assert!(x < self.width && y < self.height, "({x}, {y})");
        assert!((0.0..=1.0).contains(&alpha), "alpha {alpha}");
        assert!(signal.iter().all(|c| (0.0..=1.0).contains(c)), "{signal:?}");
        self.blends.push((x, y, alpha));
    }
}

/// A number from 0 to 1.
fn unit(tc: &TestCase) -> f32 {
    tc.draw(gs::floats::<f32>().min_value(0.0).max_value(1.0))
}

/// A number no further than `most` from 0.
fn small(tc: &TestCase, most: f32) -> f32 {
    tc.draw(gs::floats::<f32>().min_value(-most).max_value(most))
}

#[hegel::test]
fn a_box_blends_only_on_the_pixels_it_covers(tc: TestCase) {
    let mut target = Recorder::new(
        tc.draw(gs::integers::<usize>().max_value(24)),
        tc.draw(gs::integers::<usize>().max_value(24)),
    );
    let (left, top) = (small(&tc, 30.0), small(&tc, 30.0));
    let (width, height) = (small(&tc, 30.0), small(&tc, 30.0));
    let bounds = Bounds {
        origin: point(px(left), px(top)),
        size: size(px(width), px(height)),
    };
    let radius = tc.draw(gs::floats::<f32>().min_value(0.0).max_value(20.0));
    let scale = tc.draw(gs::floats::<f32>().min_value(0.1).max_value(4.0));
    let color = Hsla::from(gpui::Rgba {
        r: unit(&tc),
        g: unit(&tc),
        b: unit(&tc),
        a: unit(&tc),
    });
    fill_rounded(&mut target, bounds, radius, color, scale);
    // Only where a pixel's center is within half a pixel of the box: where
    // the pixel itself is over it, which takes no rounding to tell.
    let (x1, y1) = (left * scale, top * scale);
    let (x2, y2) = ((left + width) * scale, (top + height) * scale);
    for &(x, y, alpha) in &target.blends {
        if alpha > 0.0 {
            let (x, y) = (x as f32, y as f32);
            assert!(
                x + 1.0 > x1.min(x2) && x < x1.max(x2),
                "{x} across {x1}..{x2}"
            );
            assert!(
                y + 1.0 > y1.min(y2) && y < y1.max(y2),
                "{y} down {y1}..{y2}"
            );
        }
    }
}

/// The eight ways a picture can be turned and mirrored, as sampling.
fn turns() -> Vec<ContentTransform> {
    vec![
        ContentTransform::IDENTITY,
        ContentTransform {
            origin: [0.0, 1.0],
            across: [0.0, -1.0],
            down: [1.0, 0.0],
        },
        ContentTransform {
            origin: [1.0, 1.0],
            across: [-1.0, 0.0],
            down: [0.0, -1.0],
        },
        ContentTransform {
            origin: [1.0, 0.0],
            across: [0.0, 1.0],
            down: [-1.0, 0.0],
        },
        ContentTransform {
            origin: [1.0, 0.0],
            across: [-1.0, 0.0],
            down: [0.0, 1.0],
        },
        ContentTransform {
            origin: [0.0, 1.0],
            across: [1.0, 0.0],
            down: [0.0, -1.0],
        },
        ContentTransform {
            origin: [0.0, 0.0],
            across: [0.0, 1.0],
            down: [1.0, 0.0],
        },
        ContentTransform {
            origin: [1.0, 1.0],
            across: [0.0, -1.0],
            down: [-1.0, 0.0],
        },
    ]
}

#[hegel::test]
fn a_picture_blends_only_where_it_goes(tc: TestCase) {
    let (width, height) = (
        tc.draw(gs::integers::<u32>().min_value(1).max_value(6)),
        tc.draw(gs::integers::<u32>().min_value(1).max_value(6)),
    );
    let count = (width * height * 4) as usize;
    let bgra = tc.draw(gs::binary().min_size(count).max_size(count));
    let image = Image::from_bgra(width, height, bgra).unwrap();
    let mut target = Recorder::new(
        tc.draw(gs::integers::<usize>().max_value(20)),
        tc.draw(gs::integers::<usize>().max_value(20)),
    );
    let rect = [
        small(&tc, 1.5),
        small(&tc, 1.5),
        small(&tc, 1.5),
        small(&tc, 1.5),
    ];
    draw_image(
        &mut target,
        &image,
        rect,
        tc.draw(gs::sampled_from(turns())),
    );
    let (target_width, target_height) = (target.width as f32, target.height as f32);
    let [x, y, w, h] = rect;
    for &(column, row, _) in &target.blends {
        let (cx, cy) = (column as f32 + 0.5, row as f32 + 0.5);
        assert!(cx >= x * target_width - 0.5 && cx <= (x + w) * target_width + 0.5);
        assert!(cy >= y * target_height - 0.5 && cy <= (y + h) * target_height + 0.5);
    }
}

#[hegel::test]
fn an_opaque_picture_over_everything_covers_every_pixel_in_its_color(tc: TestCase) {
    let (width, height) = (
        tc.draw(gs::integers::<u32>().min_value(1).max_value(5)),
        tc.draw(gs::integers::<u32>().min_value(1).max_value(5)),
    );
    let [b, g, r] = [
        tc.draw(gs::integers::<u8>()),
        tc.draw(gs::integers::<u8>()),
        tc.draw(gs::integers::<u8>()),
    ];
    let bgra = [b, g, r, 255].repeat((width * height) as usize);
    let image = Image::from_bgra(width, height, bgra).unwrap();
    let (columns, rows) = (
        tc.draw(gs::integers::<usize>().min_value(1).max_value(12)),
        tc.draw(gs::integers::<usize>().min_value(1).max_value(12)),
    );
    let mut picture = crate::render::testing::canvas(columns, rows, |_, _| [0; 3]);
    draw_image(
        &mut picture,
        &image,
        [0.0, 0.0, 1.0, 1.0],
        tc.draw(gs::sampled_from(turns())),
    );
    let expected = [r, g, b].map(|c| u16::from(c) * 257);
    for pixel in &picture.pixels {
        for (seen, expected) in pixel.iter().zip(expected) {
            assert!(seen.abs_diff(expected) <= 1, "{pixel:?}, not {expected:?}");
        }
    }
}

#[hegel::test]
fn a_clip_and_its_inverse_take_each_pixel_once_between_them(tc: TestCase) {
    let (width, height) = (
        tc.draw(gs::integers::<usize>().max_value(12)),
        tc.draw(gs::integers::<usize>().max_value(12)),
    );
    let rect = [
        small(&tc, 16.0),
        small(&tc, 16.0),
        small(&tc, 16.0),
        small(&tc, 16.0),
    ];
    let mut target = Recorder::new(width, height);
    for inverse in [false, true] {
        let mut clipped = Clipped {
            target: &mut target,
            rect,
            inverse,
        };
        for y in 0..height {
            for x in 0..width {
                clipped.blend(x, y, [0.5; 3], 1.0);
            }
        }
    }
    let mut taken: Vec<(usize, usize)> = target.blends.iter().map(|&(x, y, _)| (x, y)).collect();
    taken.sort_unstable();
    let every: Vec<(usize, usize)> = (0..width)
        .flat_map(|x| (0..height).map(move |y| (x, y)))
        .collect();
    assert_eq!(taken, every);
}

#[hegel::test]
fn a_drawing_and_its_inverse_share_each_pixel_between_them(tc: TestCase) {
    let (width, height) = (
        tc.draw(gs::integers::<usize>().max_value(12)),
        tc.draw(gs::integers::<usize>().max_value(12)),
    );
    let corners: [[f32; 2]; 3] = [0, 1, 2].map(|_| [small(&tc, 16.0), small(&tc, 16.0)]);
    let edges: Vec<Edge> = (0..3)
        .map(|at| [corners[at], corners[(at + 1) % 3]])
        .collect();
    let mut target = Recorder::new(width, height);
    for inverse in [false, true] {
        let mut shaped = Shaped::new(&mut target, &edges, inverse);
        for y in 0..height {
            for x in 0..width {
                shaped.blend(x, y, [0.5; 3], 0.5);
            }
        }
    }
    let mut shares = vec![0.0; width * height];
    for &(x, y, alpha) in &target.blends {
        assert!(alpha > 0.0, "({x}, {y}) blended with nothing");
        shares[y * width + x] += alpha;
    }
    for (at, share) in shares.iter().enumerate() {
        assert!((share - 0.5).abs() < 1e-5, "{corners:?} at {at}: {share}");
    }
}

#[hegel::test]
fn a_picture_read_between_pixels_is_between_its_neighbours(tc: TestCase) {
    let (width, height) = (
        tc.draw(gs::integers::<usize>().min_value(1).max_value(5)),
        tc.draw(gs::integers::<usize>().min_value(1).max_value(5)),
    );
    let values = tc.draw(
        gs::vecs(gs::floats::<f32>().min_value(-100.0).max_value(100.0))
            .min_size(width * height)
            .max_size(width * height),
    );
    let pixel = |x: usize, y: usize| [values[y * width + x]];
    let (x, y) = (small(&tc, 8.0), small(&tc, 8.0));
    let [read] = bilinear(x, y, width, height, pixel);
    let (least, most) = values
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(l, m), &v| {
            (l.min(v), m.max(v))
        });
    assert!(
        read >= least - 1e-3 && read <= most + 1e-3,
        "{read} outside {least}..{most}"
    );
    // On a pixel, it's that pixel.
    let (column, row) = (
        tc.draw(gs::integers::<usize>().max_value(width - 1)),
        tc.draw(gs::integers::<usize>().max_value(height - 1)),
    );
    let [on] = bilinear(column as f32, row as f32, width, height, pixel);
    assert_eq!(on, values[row * width + column]);
}

#[hegel::test]
fn a_flat_slope_is_read_back_as_itself_between_pixels(tc: TestCase) {
    let (width, height) = (
        tc.draw(gs::integers::<usize>().min_value(1).max_value(5)),
        tc.draw(gs::integers::<usize>().min_value(1).max_value(5)),
    );
    let (across, down) = (small(&tc, 4.0) - 2.0, small(&tc, 4.0) - 2.0);
    let slope = |x: f32, y: f32| across * x + down * y;
    let pixel = |x: usize, y: usize| [slope(x as f32, y as f32)];
    let (x, y) = (small(&tc, 8.0) - 1.0, small(&tc, 8.0) - 1.0);
    let [read] = bilinear(x, y, width, height, pixel);
    // Past the edges, the edge's.
    let (x, y) = (
        x.clamp(0.0, (width - 1) as f32),
        y.clamp(0.0, (height - 1) as f32),
    );
    assert!((read - slope(x, y)).abs() < 1e-3, "{read} at {x}, {y}");
}

#[hegel::test]
fn a_rows_most_within_reach_is_the_most_of_those_around_each_pixel(tc: TestCase) {
    let row = tc.draw(gs::vecs(gs::integers::<u16>()).max_size(40));
    let reach = tc.draw(gs::integers::<usize>().max_value(25));
    let (mut most, mut blocks) = (Vec::new(), Vec::new());
    row_most(&row, reach, &mut most, &mut blocks);
    let around = |x: usize| {
        let within = x.saturating_sub(reach)..(x + reach + 1).min(row.len());
        row[within].iter().copied().max().unwrap_or(0)
    };
    let looked: Vec<u16> = (0..row.len()).map(around).collect();
    assert_eq!(most, looked);
}

#[hegel::test]
fn a_shape_grown_keeps_what_it_covered_and_reaches_no_further_than_it_grew(tc: TestCase) {
    let width = tc.draw(gs::integers::<usize>().min_value(1).max_value(12));
    let height = tc.draw(gs::integers::<usize>().min_value(1).max_value(12));
    let mut shapes = Shapes::default();
    shapes.shape.clear((width, height), [0, 0, width, height]);
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(6)) {
        let (x, y) = (
            tc.draw(gs::integers::<usize>().max_value(width - 1)),
            tc.draw(gs::integers::<usize>().max_value(height - 1)),
        );
        shapes.shape.blend(x, y, [unit(&tc); 3], unit(&tc));
    }
    let drawn = shapes.shape.pixels.clone();
    let grown = [
        tc.draw(gs::floats::<f32>().min_value(0.0).max_value(6.0)),
        tc.draw(gs::floats::<f32>().min_value(0.0).max_value(6.0)),
    ];
    shapes.grow(grown);
    let [across, down] = grown.map(|width| width.ceil() as usize + 1);
    for (at, &pixel) in shapes.shape.pixels.iter().enumerate() {
        let (x, y) = (at % width, at / width);
        assert!(
            covered(pixel) >= covered(drawn[at]),
            "({x}, {y}) less covered"
        );
        let near = (y.saturating_sub(down)..(y + down + 1).min(height)).flat_map(|row| {
            (x.saturating_sub(across)..(x + across + 1).min(width)).map(move |x| (x, row))
        });
        let most = near.map(|(x, y)| drawn[y * width + x] >> 8).max();
        assert!(
            pixel >> 8 <= most.unwrap_or(0),
            "({x}, {y}) covered from afar"
        );
    }
}

/// Any box, in a color of any alpha, anywhere on a block `TEXT_HEIGHT`
/// tall.
fn any_box(tc: &TestCase) -> Paint {
    Paint::Box {
        bounds: Bounds {
            origin: point(px(small(tc, 800.0)), px(small(tc, 800.0))),
            size: size(px(small(tc, 400.0)), px(small(tc, 400.0))),
        },
        radius: px(tc.draw(gs::floats::<f32>().min_value(0.0).max_value(40.0))),
        color: Hsla::from(gpui::Rgba {
            r: unit(tc),
            g: unit(tc),
            b: unit(tc),
            a: unit(tc),
        }),
    }
}

#[hegel::test(test_cases = 40)]
fn a_shape_is_laid_over_each_pixel_once_at_most(tc: TestCase) {
    let paints = (0..tc.draw(gs::integers::<usize>().max_value(4)))
        .map(|_| any_box(&tc))
        .collect();
    let cut = (0..tc.draw(gs::integers::<usize>().max_value(2)))
        .map(|_| any_box(&tc))
        .collect();
    let grown = [
        tc.draw(gs::floats::<f32>().min_value(0.0).max_value(100.0)),
        tc.draw(gs::floats::<f32>().min_value(0.0).max_value(100.0)),
    ];
    let shape = Paint::Shape { paints, grown, cut };
    let mut target = Recorder::new(
        tc.draw(gs::integers::<usize>().max_value(30)),
        tc.draw(gs::integers::<usize>().min_value(1).max_value(30)),
    );
    let cx = gpui::TestAppContext::single();
    let text_system = cx.update(|cx| cx.text_system().clone());
    draw_text(&mut target, &[shape], &text_system);
    cx.quit();
    let mut laid: Vec<(usize, usize)> = target.blends.iter().map(|&(x, y, _)| (x, y)).collect();
    laid.sort_unstable();
    let before = laid.len();
    laid.dedup();
    assert_eq!(laid.len(), before, "a pixel laid twice");
}

/// What `matrix` maps from to `[x, y]`, over how far it is, by Cramer's
/// rule: across, down and one, each over it; none if it maps all of it
/// onto a line.
fn mapped_from(matrix: [[f64; 3]; 3], [x, y]: [f64; 2]) -> Option<[f64; 3]> {
    let det = |m: [[f64; 3]; 3]| {
        m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
            - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
            + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
    };
    let whole = det(matrix);
    let to = [x, y, 1.0];
    (whole != 0.0).then(|| {
        [0, 1, 2].map(|column| {
            let mut replaced = matrix;
            for (row, at) in replaced.iter_mut().zip(to) {
                row[column] = at;
            }
            det(replaced) / whole
        })
    })
}

#[hegel::test]
fn a_turned_box_shows_only_where_it_shows_from_and_all_of_it_in_front(tc: TestCase) {
    let width = tc.draw(gs::integers::<usize>().min_value(1).max_value(40));
    let mut target = Recorder::new(width, TEXT_HEIGHT as usize);
    let [left, top] = [small(&tc, 10.0) + 15.0, small(&tc, 10.0) + 15.0];
    let [across, down] = [unit(&tc) * 30.0, unit(&tc) * 30.0];
    // Turned, slanted and sized about a point, and toward or away from
    // the eye.
    let angle = small(&tc, std::f32::consts::PI);
    let (slant, scale) = (small(&tc, 1.0), 0.25 + unit(&tc) * 3.75);
    let pivot = [unit(&tc) * 40.0, unit(&tc) * 40.0];
    let (sin, cos) = angle.sin_cos();
    let turned = [
        [cos * scale, (cos * slant - sin) * scale],
        [sin * scale, (sin * slant + cos) * scale],
    ];
    let moved = |row: [f32; 2], at: f32| at - row[0] * pivot[0] - row[1] * pivot[1];
    let projection = Projection {
        matrix: [
            [turned[0][0], turned[0][1], moved(turned[0], pivot[0])],
            [turned[1][0], turned[1][1], moved(turned[1], pivot[1])],
            [small(&tc, 0.02), small(&tc, 0.02), 1.0],
        ],
        floor: 1e-3 + unit(&tc) / 2.0,
        stretch: 1.0,
    };
    let paint = Paint::Turned {
        projection,
        paints: vec![Paint::Box {
            bounds: Bounds {
                origin: point(px(left), px(top)),
                size: size(px(across), px(down)),
            },
            radius: px(0.),
            color: Hsla::from(gpui::Rgba {
                r: unit(&tc),
                g: unit(&tc),
                b: unit(&tc),
                a: 1.0,
            }),
        }],
    };
    let cx = gpui::TestAppContext::with_native_text();
    let text_system = cx.update(|cx| cx.text_system().clone());
    draw_text(&mut target, &[paint], &text_system);
    cx.quit();
    let matrix = projection.matrix.map(|row| row.map(f64::from));
    let floor = f64::from(projection.floor);
    // Where each pixel it's laid on shows from: in front of its floor, and
    // within a pixel and a half of the box, as far as the pixels it's
    // drawn on there are read between.
    let (right, bottom) = (left + across, top + down);
    let shown_from = |x: usize, y: usize| {
        let [from_x, from_y, near] = mapped_from(matrix, [x as f64 + 0.5, y as f64 + 0.5])?;
        (near > 0.0 && near * floor < 1.0)
            .then(|| [from_x / near, from_y / near].map(|at| at as f32))
    };
    for &(x, y, alpha) in &target.blends {
        assert!(alpha > 0.0, "({x}, {y})");
        let Some([from_x, from_y]) = shown_from(x, y) else {
            panic!("({x}, {y}) shows from behind the eye");
        };
        assert!(
            (left - 1.501..=right + 1.501).contains(&from_x)
                && (top - 1.501..=bottom + 1.501).contains(&from_y),
            "({x}, {y}) shows from {from_x}, {from_y}"
        );
    }
    // And where it shows from well within the box, all of it, once.
    let mut laid = vec![0.0; width * TEXT_HEIGHT as usize];
    for &(x, y, alpha) in &target.blends {
        assert_eq!(laid[y * width + x], 0.0, "({x}, {y}) laid twice");
        laid[y * width + x] = alpha;
    }
    for (at, alpha) in laid.into_iter().enumerate() {
        let (x, y) = (at % width, at / width);
        let Some([from_x, from_y]) = shown_from(x, y) else {
            continue;
        };
        if (left + 1.51..right - 1.51).contains(&from_x)
            && (top + 1.51..bottom - 1.51).contains(&from_y)
        {
            assert!(alpha > 0.999, "({x}, {y}) from {from_x}, {from_y}: {alpha}");
        }
    }
}

#[hegel::test]
fn a_blurred_box_spreads_no_further_than_its_blur_reaches(tc: TestCase) {
    let (width, height) = (
        tc.draw(gs::integers::<usize>().max_value(80)),
        tc.draw(gs::integers::<usize>().min_value(1).max_value(80)),
    );
    // A box and a blur in the target's pixels, around and on it, the blur
    // as wide as it takes boxes to blur as wide some of the time.
    let scale = height as f32 / TEXT_HEIGHT;
    let pixels = |least: f32, most: f32| {
        tc.draw(gs::floats::<f32>().min_value(least).max_value(most)) / scale
    };
    let bounds = Bounds {
        origin: point(
            px(pixels(-10.0, width as f32 + 10.0)),
            px(pixels(-10.0, height as f32 + 10.0)),
        ),
        size: size(
            px(pixels(-5.0, width as f32)),
            px(pixels(-5.0, height as f32)),
        ),
    };
    let widest = if tc.draw(gs::booleans()) { 30.0 } else { 3.0 };
    let blur = Blur {
        sigma: [0, 1].map(|_| pixels(0.0, widest)),
        passes: tc.draw(gs::integers::<u8>().max_value(12)),
    };
    let Paint::Box { radius, color, .. } = any_box(&tc) else {
        unreachable!()
    };
    let paint = Paint::Box {
        bounds,
        radius,
        color,
    };
    let cx = gpui::TestAppContext::single();
    let text_system = cx.update(|cx| cx.text_system().clone());
    let mut unblurred = Recorder::new(width, height);
    draw_text(&mut unblurred, std::slice::from_ref(&paint), &text_system);
    let mut blurred = Recorder::new(width, height);
    let paints = vec![paint];
    draw_text(
        &mut blurred,
        &[Paint::Blurred { blur, paints }],
        &text_system,
    );
    cx.quit();
    let reach = blur.reach(scale).map(|reach| reach as f32);
    let sides = [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()];
    let sides = sides.map(|side| f32::from(side) * scale);
    let [left, top] = [0, 1].map(|at| sides[at].min(sides[at + 2]).floor() - reach[at]);
    let [right, bottom] = [0, 1].map(|at| sides[at].max(sides[at + 2]).ceil() + reach[at]);
    for &(x, y, _) in &blurred.blends {
        let (x, y) = (x as f32, y as f32);
        assert!(
            left <= x && x < right && top <= y && y < bottom,
            "({x}, {y}) past {:?}",
            [left, top, right, bottom]
        );
    }
    let mut laid: Vec<(usize, usize)> = blurred.blends.iter().map(|&(x, y, _)| (x, y)).collect();
    laid.sort_unstable();
    let before = laid.len();
    laid.dedup();
    assert_eq!(laid.len(), before, "a pixel laid twice");
}

#[hegel::test]
fn a_blurred_box_keeps_what_it_covered_where_all_its_blur_lands_on_its_target(tc: TestCase) {
    let height = tc.draw(gs::integers::<usize>().min_value(30).max_value(80));
    let scale = height as f32 / TEXT_HEIGHT;
    let pixels =
        |least: f32, most: f32| tc.draw(gs::floats::<f32>().min_value(least).max_value(most));
    // No pass past what libass pads, so none of it's cut.
    let blur = Blur {
        sigma: [0, 1].map(|_| pixels(0.0, 3.0) / scale),
        passes: tc.draw(gs::integers::<u8>().max_value(3)),
    };
    let [across, down] = blur.reach(scale).map(|reach| reach as f32);
    // A pixel to spare each way, for the box's sides in the script's units.
    let (wide, room) = (pixels(1.0, 20.0), height as f32 - 2.0 * down - 2.0);
    let tall = pixels(1.0, room.min(20.0));
    let (left, top) = (
        across + 1.0 + pixels(0.0, 10.0),
        down + 1.0 + pixels(0.0, room - tall),
    );
    let width = (left + wide + across + 1.0).ceil() as usize
        + tc.draw(gs::integers::<usize>().max_value(5));
    let paint = Paint::Box {
        bounds: Bounds {
            origin: point(px(left / scale), px(top / scale)),
            size: size(px(wide / scale), px(tall / scale)),
        },
        radius: px(pixels(0.0, 10.0) / scale),
        color: Hsla::white(),
    };
    let cx = gpui::TestAppContext::single();
    let text_system = cx.update(|cx| cx.text_system().clone());
    let mut unblurred = Recorder::new(width, height);
    draw_text(&mut unblurred, std::slice::from_ref(&paint), &text_system);
    let mut blurred = Recorder::new(width, height);
    let paints = vec![paint];
    draw_text(
        &mut blurred,
        &[Paint::Blurred { blur, paints }],
        &text_system,
    );
    cx.quit();
    let mass = |laid: &Recorder| laid.blends.iter().map(|&(.., a)| f64::from(a)).sum::<f64>();
    let (was, is) = (mass(&unblurred), mass(&blurred));
    assert!((was - is).abs() <= 1e-3 * was + 1e-3, "{was}, now {is}");
}

/// Any amount, however far: from none past what a float holds.
fn any_amount(tc: &TestCase) -> f32 {
    tc.draw(hegel::one_of!(
        gs::floats::<f32>().min_value(0.0).max_value(1e4),
        gs::floats::<f32>().min_value(1e4).max_value(f32::MAX),
        gs::just(f32::INFINITY),
        gs::just(f32::NAN),
    ))
}

#[hegel::test(test_cases = 40)]
fn a_shape_grown_and_blurred_however_far_is_drawn_in_bounded_room(tc: TestCase) {
    let shape = Paint::Shape {
        paints: vec![any_box(&tc)],
        grown: [any_amount(&tc), any_amount(&tc)],
        cut: Vec::new(),
    };
    let blurred = Paint::Blurred {
        blur: gpui::Blur {
            sigma: [any_amount(&tc), any_amount(&tc)],
            passes: tc.draw(gs::integers::<u8>()),
        },
        paints: vec![shape],
    };
    let (width, height) = (
        tc.draw(gs::integers::<usize>().min_value(1).max_value(40)),
        tc.draw(gs::integers::<usize>().min_value(1).max_value(40)),
    );
    let mut target = Recorder::new(width, height);
    let cx = gpui::TestAppContext::single();
    let text_system = cx.update(|cx| cx.text_system().clone());
    let mut drawing = Drawing {
        scale: height as f32 / TEXT_HEIGHT,
        shift: [0; 2],
        stretch: 1.0,
        glyphs: GlyphCache::default(),
        shapes: Shapes::default(),
        warp: Warp::default(),
        blurring: Blurring::default(),
        edges: Vec::new(),
        silhouettes: false,
        text_system: &text_system,
    };
    drawing.draw(&mut target, &[blurred]);
    let (across, down) = drawing.blurring.warp.size();
    let past = 2 * (BLURRED_PAST as usize + 1);
    assert!(
        across <= width + past && down <= height + past,
        "{across} × {down} for {width} × {height}"
    );
    cx.quit();
}

#[hegel::test(test_cases = 30)]
fn a_line_bordered_shadowed_and_blurred_however_far_is_drawn(tc: TestCase) {
    use std::sync::Arc;

    use crate::ass::{Dialogue, Script, parse};
    use crate::cue::CueContent;
    use crate::style::SubtitleStyle;

    let far = || gs::from_regex(r"[0-9]{1,6}(\.[0-9]{1,3})?(e[0-9]{1,2})?");
    let layout = || gs::integers::<u32>().min_value(1).max_value(4000);
    let script = Script::parse(&format!(
        "[Script Info]\nPlayResX: 384\nPlayResY: 288\nLayoutResX: {}\nLayoutResY: {}\n\
         ScaledBorderAndShadow: {}\n[V4+ Styles]\n\
         Format: Name, Fontname, Fontsize, BorderStyle, Outline, Shadow, Alignment\n\
         Style: Default,Helvetica,20,{},{},{},2\n",
        tc.draw(layout()),
        tc.draw(layout()),
        tc.draw(gs::sampled_from(vec!["yes", "no"])),
        tc.draw(gs::sampled_from(vec![1, 3])),
        tc.draw(far()),
        tc.draw(far()),
    ));
    let tags = format!(
        r"{{\bord{}\xbord{}\shad{}\blur{}\be{}}}Hi",
        tc.draw(far()),
        tc.draw(far()),
        tc.draw(far()),
        tc.draw(far()),
        tc.draw(gs::integers::<u32>().max_value(300)),
    );
    let source = format!("0,0,Default,,0,0,0,,{tags}");
    let line = Dialogue::parse(&source);
    let texts: Vec<_> = parse(line.text, Some((&script, &line)))
        .into_iter()
        .collect();
    let cue = Arc::new(CueContent {
        texts,
        bitmaps: Vec::new(),
    });
    let (width, height) = (
        tc.draw(gs::integers::<usize>().min_value(1).max_value(48)),
        tc.draw(gs::integers::<usize>().min_value(1).max_value(36)),
    );
    let mut target = Recorder::new(width, height);
    let mut cx = gpui::TestAppContext::with_native_text();
    cx.add_empty_window().update(|window, cx| {
        let paints = text_overlay(
            CueLayout {
                cues: &[cue],
                style: &SubtitleStyle::default(),
                font: &"Helvetica".into(),
                framing: None,
                places: &mut crate::render::Places::default(),
                text_system: window.text_system(),
            },
            (width as f32, height as f32),
        );
        draw_text(&mut target, &paints, cx.text_system());
    });
    cx.quit();
}
