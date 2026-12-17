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

/// A target's width and height, from `least` tall: up to 300 pixels
/// wide, so its rows are laid more than a span at a time, and then 3
/// tall at most, else up to `tallest`.
fn target_size(tc: &TestCase, least: usize, tallest: usize) -> (usize, usize) {
    let width = tc.draw(gs::integers::<usize>().max_value(300));
    let tallest = if width > 24 { 3.max(least) } else { tallest };
    let height = tc.draw(gs::integers::<usize>().min_value(least).max_value(tallest));
    (width, height)
}

#[hegel::test]
fn a_box_blends_only_on_the_pixels_it_covers_and_all_of_those_well_within_it(tc: TestCase) {
    let (target_width, target_height) = target_size(&tc, 0, 24);
    let mut target = Recorder::new(target_width, target_height);
    let scale = tc.draw(gs::floats::<f32>().min_value(0.1).max_value(4.0));
    // Anywhere on the target or a little past it, in its pixels; or
    // across all of it, as a row longer than a span is laid in more than
    // one, and random boxes are seldom that long.
    let far = (target_width.max(target_height) + 10) as f32;
    let (mut left, top) = (small(&tc, far) / scale, small(&tc, far) / scale);
    let (mut width, height) = (small(&tc, far) / scale, small(&tc, far) / scale);
    if tc.draw(gs::booleans()) {
        left = -tc.draw(gs::floats::<f32>().min_value(0.0).max_value(4.0)) / scale;
        width = (target_width as f32 + 8.0) / scale;
    }
    let bounds = Bounds {
        origin: point(px(left), px(top)),
        size: size(px(width), px(height)),
    };
    let radius = tc.draw(gs::floats::<f32>().min_value(0.0).max_value(20.0));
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
    // Each pixel whose middle is half a pixel within each side, and as
    // far as its corners round, all in its color's alpha, once; a little
    // more for what f32 rounds.
    let mut laid = vec![Vec::new(); target_width * target_height];
    for &(x, y, alpha) in &target.blends {
        laid[y * target_width + x].push(alpha);
    }
    let alpha = gpui::Rgba::from(color).a;
    let within = (radius * scale).max(0.5) + 0.01;
    for (at, laid) in laid.iter().enumerate() {
        let (x, y) = (
            (at % target_width) as f32 + 0.5,
            (at / target_width) as f32 + 0.5,
        );
        if x - x1 >= within && x2 - x >= within && y - y1 >= within && y2 - y >= within {
            assert_eq!(laid, &[alpha], "({x}, {y}) in {x1}..{x2}, {y1}..{y2}");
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
fn a_picture_shows_from_the_corner_its_turn_starts_at_along_and_down_as_it_says(tc: TestCase) {
    let (width, height) = (
        tc.draw(gs::integers::<usize>().min_value(1).max_value(6)),
        tc.draw(gs::integers::<usize>().min_value(1).max_value(6)),
    );
    // Each pixel its own: as blue as far as it is into the picture.
    let colors: Vec<[u8; 3]> = (0..width * height)
        .map(|at| {
            [
                at as u8 * 7,
                tc.draw(gs::integers::<u8>()),
                tc.draw(gs::integers::<u8>()),
            ]
        })
        .collect();
    let bgra = colors
        .iter()
        .flat_map(|&[b, g, r]| [b, g, r, 255])
        .collect();
    let image = Image::from_bgra(width as u32, height as u32, bgra).unwrap();
    let sampling = tc.draw(gs::sampled_from(turns()));
    // As many pixels each way as it shows, turned or not.
    let turned = sampling.across[0] == 0.0;
    let (columns, rows) = if turned {
        (height, width)
    } else {
        (width, height)
    };
    let mut picture = crate::render::testing::canvas(columns, rows, |_, _| [0; 3]);
    draw_image(&mut picture, &image, [0.0, 0.0, 1.0, 1.0], sampling);
    // The picture's pixel `steps` of its pixels on from the corner its
    // turn starts at, as the target has it: to a unit, as it's rounded.
    let corner = [
        sampling.origin[0] * (width - 1) as f32,
        sampling.origin[1] * (height - 1) as f32,
    ];
    let assert_shows = |at: usize, steps: [f32; 2]| {
        let [x, y] = [0, 1].map(|axis| (corner[axis] + steps[axis]) as usize);
        let [b, g, r] = colors[y * width + x];
        let expected = [r, g, b].map(|c| u16::from(c) * 257);
        let seen = picture.pixels[at];
        assert!(
            seen.iter()
                .zip(expected)
                .all(|(seen, expected)| seen.abs_diff(expected) <= 1),
            "{seen:?} at {at}, not ({x}, {y}): {expected:?}"
        );
    };
    assert_shows(0, [0.0; 2]);
    if columns > 1 {
        assert_shows(1, sampling.across);
    }
    if rows > 1 {
        assert_shows(columns, sampling.down);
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
fn a_clip_and_its_inverse_take_each_pixel_once_between_them_each_on_its_side(tc: TestCase) {
    let (width, height) = target_size(&tc, 0, 12);
    let far = (width.max(height) + 4) as f32;
    let rect = [
        small(&tc, far),
        small(&tc, far),
        small(&tc, far),
        small(&tc, far),
    ];
    let mut target = Recorder::new(width, height);
    // Each pixel, and whether the inverse took it.
    let mut taken = Vec::new();
    for inverse in [false, true] {
        let mut clipped = Clipped {
            target: &mut target,
            rect,
            inverse,
        };
        // Some of each row a pixel at a time, the rest as a span.
        for y in 0..height {
            let apart = tc.draw(gs::integers::<usize>().max_value(width));
            for x in 0..apart {
                clipped.blend(x, y, [0.5; 3], 1.0);
            }
            clipped.blend_span(apart, y, [0.5; 3], &vec![1.0; width - apart]);
        }
        let laid = target.blends.drain(..).map(|(x, y, _)| (x, y, inverse));
        taken.extend(laid);
    }
    // Those all within the rect by the clip, those all past it by its
    // inverse.
    let [left, top, right, bottom] = rect;
    for &(x, y, inverse) in &taken {
        let (x, y) = (x as f32, y as f32);
        let within = left <= x && x + 1.0 <= right && top <= y && y + 1.0 <= bottom;
        let past = x + 1.0 <= left || right <= x || y + 1.0 <= top || bottom <= y;
        assert!(
            !(within && inverse || past && !inverse),
            "({x}, {y}) in {rect:?}"
        );
    }
    let mut taken: Vec<(usize, usize)> = taken.into_iter().map(|(x, y, _)| (x, y)).collect();
    taken.sort_unstable();
    let every: Vec<(usize, usize)> = (0..width)
        .flat_map(|x| (0..height).map(move |y| (x, y)))
        .collect();
    assert_eq!(taken, every);
}

/// How much of the pixel at `x`, `y` a triangle of `corners` covers:
/// the triangle cut to the pixel's sides, as a polygon, and its area.
fn covers(corners: [[f64; 2]; 3], x: f64, y: f64) -> f64 {
    let mut polygon = corners.to_vec();
    for (axis, side, before) in [
        (0, x, false),
        (0, x + 1.0, true),
        (1, y, false),
        (1, y + 1.0, true),
    ] {
        let inside = |point: [f64; 2]| (point[axis] <= side) == before || point[axis] == side;
        let mut cut = Vec::with_capacity(polygon.len() + 1);
        for (at, &point) in polygon.iter().enumerate() {
            let next = polygon[(at + 1) % polygon.len()];
            if inside(point) {
                cut.push(point);
            }
            if inside(point) != inside(next) {
                let t = (side - point[axis]) / (next[axis] - point[axis]);
                cut.push([
                    point[0] + t * (next[0] - point[0]),
                    point[1] + t * (next[1] - point[1]),
                ]);
            }
        }
        polygon = cut;
        if polygon.is_empty() {
            return 0.0;
        }
    }
    let twice: f64 = (0..polygon.len())
        .map(|at| {
            let (a, b) = (polygon[at], polygon[(at + 1) % polygon.len()]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    twice.abs() / 2.0
}

#[hegel::test]
fn a_drawing_and_its_inverse_share_each_pixel_between_them_as_it_covers_it(tc: TestCase) {
    let (width, height) = (
        tc.draw(gs::integers::<usize>().max_value(12)),
        tc.draw(gs::integers::<usize>().max_value(12)),
    );
    // A triangle anywhere, or all on the target.
    let on = tc.draw(gs::booleans());
    let corner = |most: usize| {
        if on {
            tc.draw(gs::floats::<f32>().min_value(0.0).max_value(most as f32))
        } else {
            small(&tc, 16.0)
        }
    };
    let mut corners: [[f32; 2]; 3] = [0, 1, 2].map(|_| [corner(width), corner(height)]);
    // Or with an edge that hardly moves across: its second corner within
    // a thousandth to a ten millionth of a pixel of its first's x, as
    // random corners almost never are.
    if tc.draw(gs::booleans()) {
        let digits = tc.draw(gs::integers::<i32>().min_value(3).max_value(7));
        let apart = small(&tc, 1.0) * 10_f32.powi(-digits);
        let x = corners[0][0] + apart;
        corners[1][0] = if on { x.clamp(0.0, width as f32) } else { x };
    }
    let edges: Vec<Edge> = (0..3)
        .map(|at| [corners[at], corners[(at + 1) % 3]])
        .collect();
    let mut target = Recorder::new(width, height);
    // How much of each pixel the drawing itself takes.
    let mut drawn = vec![0.0; width * height];
    for inverse in [false, true] {
        let mut shaped = Shaped::new(&mut target, &edges, inverse);
        for y in 0..height {
            for x in 0..width {
                shaped.blend(x, y, [0.5; 3], 0.5);
            }
        }
        if !inverse {
            for &(x, y, alpha) in &target.blends {
                drawn[y * width + x] += f64::from(alpha);
            }
        }
    }
    // Each pixel as much as the triangle covers it, half of that as its
    // alpha is half; to f32's rounding of where its edges cross the
    // pixel, a few of its ulps of 16.
    let triangle = corners.map(|corner| corner.map(f64::from));
    for (at, drawn) in drawn.iter().enumerate() {
        let (x, y) = ((at % width) as f64, (at / width) as f64);
        let covers = covers(triangle, x, y);
        assert!(
            (2.0 * drawn - covers).abs() <= 1e-5,
            "{corners:?} at ({x}, {y}): {drawn} of {covers}"
        );
    }
    let covered: f64 = drawn.iter().sum();
    // On the target, all its area: half of it, as each pixel's alpha is
    // half; to f32's rounding of each pixel's share, a few of its ulps.
    if on {
        let [a, b, c] = corners.map(|corner| corner.map(f64::from));
        let area = ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0;
        assert!(
            (2.0 * covered - area).abs() <= 1e-5 * area + 1e-5,
            "{corners:?}: {covered} of {area}"
        );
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
    let [across, down] = grown.map(|width| width.ceil() as usize);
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
        // And at least as covered as each pixel along its row and column
        // as far as it grows whole pixels.
        let [across, down] = grown.map(|width| width.floor() as usize);
        let row = (x.saturating_sub(across)..(x + across + 1).min(width)).map(|x| (x, y));
        let column = (y.saturating_sub(down)..(y + down + 1).min(height)).map(|y| (x, y));
        let least = row
            .chain(column)
            .map(|(x, y)| drawn[y * width + x] >> 8)
            .max();
        assert!(
            pixel >> 8 >= least.unwrap_or(0),
            "({x}, {y}) less covered than one it grew over"
        );
    }
}

/// Any box, in a color of any alpha, anywhere on a block `TEXT_HEIGHT`
/// tall.
fn any_box(tc: &TestCase) -> Paint {
    box_within(tc, 800.0)
}

/// Any box, in a color of any alpha, `far` from the block's corner at
/// most, as wide and tall as half that.
fn box_within(tc: &TestCase, far: f32) -> Paint {
    Paint::Box {
        bounds: Bounds {
            origin: point(px(small(tc, far)), px(small(tc, far))),
            size: size(px(small(tc, far / 2.0)), px(small(tc, far / 2.0))),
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
    let (width, height) = target_size(&tc, 1, 30);
    // As far past the target as it's wide, in its pixels.
    let far = 2.0 * width.max(height) as f32 * TEXT_HEIGHT / height as f32;
    // Some across all of the target, as a run longer than a span is laid
    // in more than one, and random boxes are seldom that long.
    let across = width as f32 * TEXT_HEIGHT / height as f32;
    let paints = (0..tc.draw(gs::integers::<usize>().max_value(4)))
        .map(|_| {
            let mut paint = box_within(&tc, far);
            if let Paint::Box { bounds, .. } = &mut paint
                && tc.draw(gs::booleans())
            {
                bounds.origin.x = px(-tc.draw(gs::floats::<f32>().min_value(0.0).max_value(4.0)));
                bounds.size.width = px(across + 8.0);
            }
            paint
        })
        .collect();
    let cut = (0..tc.draw(gs::integers::<usize>().max_value(2)))
        .map(|_| box_within(&tc, far))
        .collect();
    let grown = [
        tc.draw(gs::floats::<f32>().min_value(0.0).max_value(100.0)),
        tc.draw(gs::floats::<f32>().min_value(0.0).max_value(100.0)),
    ];
    let shape = Paint::Shape { paints, grown, cut };
    let mut target = Recorder::new(width, height);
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
    // Any height, so the block is drawn smaller or larger.
    let height = tc.draw(
        gs::integers::<usize>()
            .min_value(1)
            .max_value(2 * TEXT_HEIGHT as usize),
    );
    let per_unit = height as f32 / TEXT_HEIGHT;
    let mut target = Recorder::new(width, height);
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
    // Where each pixel it's laid on shows from, in the target's pixels: in
    // front of its floor, and within a pixel and a half of the box, as far
    // as the pixels it's drawn on there are read between. The projection
    // maps the block's units, each `per_unit` of the target's pixels.
    let [left, top, across, down] = [left, top, across, down].map(|at| at * per_unit);
    let (right, bottom) = (left + across, top + down);
    let per_unit = f64::from(per_unit);
    let shown_from = |x: usize, y: usize| {
        let at = [x as f64 + 0.5, y as f64 + 0.5].map(|at| at / per_unit);
        let [from_x, from_y, near] = mapped_from(matrix, at)?;
        (near > 0.0 && near * floor < 1.0)
            .then(|| [from_x / near, from_y / near].map(|at| (at * per_unit) as f32))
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
    let mut laid = vec![0.0; width * height];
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
    // Some of the time so slight it blurs nothing, and some of the time
    // as wide as it takes boxes to blur as wide.
    let widest = tc.draw(gs::sampled_from(vec![0.03, 3.0, 30.0]));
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
    let mut blurred = Recorder::new(width, height);
    let paints = vec![paint];
    draw_text(
        &mut blurred,
        &[Paint::Blurred { blur, paints }],
        &text_system,
    );
    cx.quit();
    // As far as its kernels reach, one after another, from the pixels the
    // box is drawn on.
    let reach = blur.sigma.map(|sigma| {
        let mut reach = 0;
        blur.kernels(sigma * scale, |kernel| {
            reach += kernel.taps * kernel.spacing
        });
        reach as f32
    });
    let sides = [bounds.left(), bounds.top(), bounds.right(), bounds.bottom()];
    let sides = sides.map(|side| f32::from(side) * scale);
    // Each side as far as f32 rounds it once it's moved to where the blur
    // is drawn: a few ulps of the furthest of them, or of a pixel.
    let slack = 4.0
        * f32::EPSILON
        * sides
            .iter()
            .fold(1.0_f32, |most, side| most.max(side.abs()));
    let [left, top] = [0, 1].map(|at| (sides[at].min(sides[at + 2]) - slack).floor() - reach[at]);
    let [right, bottom] =
        [0, 1].map(|at| (sides[at].max(sides[at + 2]) + slack).ceil() + reach[at]);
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
        tc.draw(gs::sampled_from(vec![0, 1, 3, 4])),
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
    let (width, height) = (
        tc.draw(gs::integers::<usize>().min_value(1).max_value(48)),
        tc.draw(gs::integers::<usize>().min_value(1).max_value(36)),
    );
    let mut cx = gpui::TestAppContext::with_native_text();
    let window = cx.add_empty_window();
    // What a line of `text` blends into a target of that size.
    let mut drawn = |text: &str| {
        let source = format!("0,0,Default,,0,0,0,,{text}");
        let line = Dialogue::parse(&source);
        let texts: Vec<_> = parse(line.text, Some((&script, &line)))
            .into_iter()
            .collect();
        let cue = Arc::new(CueContent {
            texts,
            bitmaps: Vec::new(),
        });
        let mut target = Recorder::new(width, height);
        window.update(|window, cx| {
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
        target.blends
    };
    let shows = |blends: &[(usize, usize, f32)]| blends.iter().any(|&(.., alpha)| alpha > 0.0);
    // Bordered, shadowed and blurred, a line still shows where it does
    // without them.
    if shows(&drawn("Hi")) {
        tc.event("shown plain");
        assert!(shows(&drawn(&tags)), "{tags} shows nothing");
    }
    cx.quit();
}
