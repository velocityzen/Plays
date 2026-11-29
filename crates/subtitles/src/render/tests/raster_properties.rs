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
        let mut shaped = Shaped::new(&mut target, edges.clone(), inverse);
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
