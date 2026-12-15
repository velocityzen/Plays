use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::*;

/// Drawing commands: command letters among numbers, whole or not, and
/// some that aren't either, of more than a byte too.
#[hegel::composite]
fn commands(tc: &TestCase) -> String {
    let piece = hegel::one_of!(
        gs::sampled_from(vec!["m", "n", "l", "b", "s", "p", "c", " ", ",", "x"]).map(str::to_owned),
        gs::text().max_size(2),
        gs::integers::<i16>().map(|n| format!(" {n}")),
        gs::from_regex(r" [-+]?[0-9]{0,3}(\.[0-9]{0,2})?(e[-+]?[0-9])?"),
    );
    tc.draw(gs::vecs(piece).max_size(40)).concat()
}

/// A shape: a move, then lines and curves to whole points.
#[hegel::composite]
fn shape(tc: &TestCase) -> String {
    let point = || gs::integers::<i16>().min_value(-300).max_value(300);
    let at = |tc: &TestCase| format!(" {} {}", tc.draw(point()), tc.draw(point()));
    let mut source = format!("m{}", at(tc));
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(6)) {
        if tc.draw(gs::booleans()) {
            source += &format!(" l{}", at(tc));
        } else {
            source += &format!(" b{}{}{}", at(tc), at(tc), at(tc));
        }
    }
    source
}

/// A drawing's edges at `scale`, where its points are.
fn edges_of(drawing: &Drawing) -> Vec<Edge> {
    let mut edges = Vec::new();
    drawing.edges(|point| point, 0.25, &mut edges);
    edges
}

#[hegel::test]
fn any_commands_make_closed_contours_of_finite_edges(tc: TestCase) {
    let source = tc.draw(commands());
    let scale = tc.draw(gs::integers::<i32>().min_value(-2).max_value(40));
    let edges = edges_of(&Drawing::parse(&source, scale));
    assert!(
        edges.iter().flatten().flatten().all(|at| at.is_finite()),
        "{source:?}: {edges:?}"
    );
    assert!(edges.iter().all(|[from, to]| from != to), "{edges:?}");
    // Each contour is closed, so every point it leaves it comes back to.
    let ends = |end: usize| {
        let mut ends: Vec<[u32; 2]> = edges
            .iter()
            .map(|edge| edge[end].map(f32::to_bits))
            .collect();
        ends.sort_unstable();
        ends
    };
    assert_eq!(ends(0), ends(1), "{source:?}");
}

/// A scale halves coordinates as many times as it's past 1; one under 1
/// is 1.
#[hegel::test]
fn a_scale_only_divides_coordinates(tc: TestCase) {
    let source = tc.draw(hegel::one_of!(commands(), shape()));
    let scale = tc.draw(gs::integers::<i32>().min_value(-4).max_value(8));
    let unit = 0.5_f32.powi(scale.max(1) - 1);
    let mut scaled = Vec::new();
    // Curves are cut where they're drawn, as finely whatever the scale.
    Drawing::parse(&source, 1).edges(|point| point.map(|at| at * unit), 0.25, &mut scaled);
    assert_eq!(
        edges_of(&Drawing::parse(&source, scale)),
        scaled,
        "{source:?}"
    );
}

#[hegel::test]
fn coverage_is_none_to_all_and_either_way_round(tc: TestCase) {
    let source = tc.draw(commands());
    let edges = edges_of(&Drawing::parse(&source, 1));
    let reversed: Vec<Edge> = edges.iter().map(|&[from, to]| [to, from]).collect();
    let at = || gs::integers::<i16>().min_value(-200).max_value(200);
    let (x, y) = (f32::from(tc.draw(at())), f32::from(tc.draw(at())));
    let covered = coverage(&edges, x, y);
    assert!((0.0..=1.0).contains(&covered), "{covered}");
    assert_eq!(covered, coverage(&reversed, x, y));
}

#[hegel::test]
fn a_mask_covers_each_pixel_as_coverage_does(tc: TestCase) {
    let source = tc.draw(commands());
    let edges = edges_of(&Drawing::parse(&source, 1));
    let at = || gs::integers::<i16>().min_value(-60).max_value(60);
    let (left, top) = (i64::from(tc.draw(at())), i64::from(tc.draw(at())));
    let size = || gs::integers::<usize>().max_value(24);
    let (width, height) = (tc.draw(size()), tc.draw(size()));
    let mask = coverage_mask(&edges, [left, top], (width, height));
    assert_eq!(mask.len(), width * height);
    // Each pixel's edges summed in another order.
    let tolerance = 1e-5 * (1 + edges.len()) as f32;
    for (at, &covered) in mask.iter().enumerate() {
        let x = (left + (at % width.max(1)) as i64) as f32;
        let y = (top + (at / width.max(1)) as i64) as f32;
        let expected = coverage(&edges, x, y);
        assert!(
            (covered - expected).abs() <= tolerance,
            "{source:?} at ({x}, {y}): {covered}, not {expected}"
        );
    }
}

#[hegel::test]
fn a_triangle_covers_its_area_across_the_pixels(tc: TestCase) {
    let at = || gs::floats::<f32>().min_value(0.0).max_value(8.0);
    let corners: [[f32; 2]; 3] = [0, 1, 2].map(|_| [tc.draw(at()), tc.draw(at())]);
    let [a, b, c] = corners;
    let area = ((b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1])).abs() / 2.0;
    let edges = [[a, b], [b, c], [c, a]];
    let covered: f32 = (0..9)
        .flat_map(|y| (0..9).map(move |x| (x, y)))
        .map(|(x, y)| coverage(&edges, x as f32, y as f32))
        .sum();
    let tolerance = 1e-3 + edges.iter().map(rounding).sum::<f32>();
    assert!(
        (covered - area).abs() < tolerance,
        "{corners:?}: {covered} of {area}, past {tolerance}"
    );
}

/// How far f32's rounding can take what `edge` covers, down the rows it
/// crosses. In each, a pixel it crosses is shaded by a difference of
/// squares, each rounded by up to 3e-8, over how far the edge leans across
/// the row, so the less it leans the more that grows, to 0.06 where
/// `right_of` takes the middle instead; x rounded by up to 2e-6 makes a
/// lean under 4e-6 as good as that. An upright edge doesn't lean and is
/// exact, and a flat one covers nothing.
fn rounding(&[[x0, y0], [x1, y1]]: &Edge) -> f32 {
    let (lean, height) = ((x1 - x0).abs(), (y1 - y0).abs());
    if lean == 0.0 || height == 0.0 {
        return 0.0;
    }
    let rows = y0.max(y1).ceil() - y0.min(y1).floor();
    // Two pixels a row, as an edge leaning less than one crosses.
    rows * 2.0 * 2.4e-7 / (lean / height).max(4e-6)
}

#[hegel::test]
fn a_bezier_is_cut_into_lines_no_further_from_it_than_the_tolerance(tc: TestCase) {
    let at = || gs::integers::<i16>().min_value(-300).max_value(300);
    let points: [[i16; 2]; 4] = [0, 1, 2, 3].map(|_| [tc.draw(at()), tc.draw(at())]);
    let tolerance = tc.draw(gs::floats::<f32>().min_value(0.05).max_value(4.0));
    let [p0, p1, p2, p3] = points;
    let source = format!(
        "m {} {} b {} {} {} {} {} {}",
        p0[0], p0[1], p1[0], p1[1], p2[0], p2[1], p3[0], p3[1]
    );
    let mut edges = Vec::new();
    Drawing::parse(&source, 1).edges(|point| point, tolerance, &mut edges);
    if edges.is_empty() {
        assert!(points.iter().all(|point| *point == p0), "{source:?}");
        return;
    }
    let points = points.map(|point| point.map(f32::from));
    let curve = |t: f32| bezier(points, t);
    // The curve is cut evenly along it, its edges in order from its start,
    // the last back to it if it ends elsewhere: each point along it is
    // near the line of the piece it's in.
    let pieces = edges.len() - usize::from(p3 != p0);
    let distance = |[x, y]: [f32; 2], [[x0, y0], [x1, y1]]: Edge| {
        let (dx, dy) = (x1 - x0, y1 - y0);
        let along = ((x - x0) * dx + (y - y0) * dy) / (dx * dx + dy * dy);
        let along = if along.is_finite() {
            along.clamp(0.0, 1.0)
        } else {
            0.0
        };
        (x - x0 - along * dx).hypot(y - y0 - along * dy)
    };
    for step in 0..=200 {
        let t = step as f32 / 200.0;
        let piece = ((t * pieces as f32) as usize).min(pieces - 1);
        let off = distance(curve(t), edges[piece]);
        // Its points are worked out in f32 near 600, where an ulp is 6e-5:
        // within 1e-3 of where they are.
        assert!(
            off <= tolerance + 1e-3,
            "{source:?} at {step}: {off} past {tolerance} from piece {piece} of {pieces}"
        );
    }
}

/// A drawing of more curves than can be cut as finely within
/// `MOST_EDGES` is cut more coarsely, to no more than that, or each of
/// its curves to one line.
#[hegel::test]
fn a_drawing_of_many_curves_is_cut_to_at_most_the_most_edges(tc: TestCase) {
    // Often bent enough, and finely enough cut, that each curve would be
    // 150 lines or more, and over 16,500 of them in all.
    let past = tc.draw(gs::booleans());
    let curves = tc.draw(
        gs::integers::<i32>()
            .min_value(if past { 110 } else { 1 })
            .max_value(3_000),
    );
    let bend = tc.draw(
        gs::integers::<i32>()
            .min_value(if past { 500 } else { 0 })
            .max_value(1_000),
    );
    let tolerance =
        tc.draw(
            gs::floats::<f32>()
                .min_value(0.01)
                .max_value(if past { 0.05 } else { 4.0 }),
        );
    let mut source = String::from("m 0 0");
    for at in 1..=curves {
        let x = at * 10;
        source += &format!(" b {} {bend} {} -{bend} {x} 0", x - 7, x - 3);
    }
    let drawing = Drawing::parse(&source, 1);
    let mut edges = Vec::new();
    drawing.edges(|point| point, tolerance, &mut edges);
    let mut straight = Vec::new();
    drawing.edges(|point| point, f32::INFINITY, &mut straight);
    assert!(
        edges.len() <= MOST_EDGES || edges == straight,
        "{curves} curves bent {bend} cut into {} edges",
        edges.len()
    );
}
