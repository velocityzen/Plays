use super::*;

/// The edges `source` draws at `scale`, where they are.
fn edges_of(source: &str, scale: i32) -> Vec<Edge> {
    let mut edges = Vec::new();
    Drawing::parse(source, scale).edges(|point| point, 0.1, &mut edges);
    edges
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
fn lines_make_a_contour_closed_back_to_its_start() {
    assert_eq!(
        edges_of("m 0 0 l 10 0 10 10 0 10", 1),
        closed(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]),
    );
    // A line back to the start isn't drawn twice.
    assert_eq!(
        edges_of("m 0 0 l 10 0 10 10 0 0", 1),
        closed(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]]),
    );
}

#[test]
fn a_move_closes_the_contour_before_it() {
    let mut both = closed(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]]);
    both.extend(closed(&[[20.0, 20.0], [30.0, 20.0], [30.0, 30.0]]));
    assert_eq!(
        edges_of("m 0 0 l 10 0 10 10 m 20 20 l 30 20 30 30", 1),
        both
    );
}

#[test]
fn n_moves_the_pen_without_closing_or_breaking_a_contour() {
    // Before a contour starts, it starts where the pen is.
    assert_eq!(
        edges_of("m 0 0 n 5 5 l 10 5 10 10", 1),
        closed(&[[5.0, 5.0], [10.0, 5.0], [10.0, 10.0]]),
    );
    // Once it has, it goes on from where it got to.
    assert_eq!(
        edges_of("m 0 0 l 10 0 n 50 50 l 10 10", 1),
        closed(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]]),
    );
}

#[test]
fn nothing_but_m_and_n_counts_until_the_first_point() {
    assert_eq!(
        edges_of("5 5 l 1 1 m 0 0 l 10 0 10 10", 1),
        closed(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]]),
    );
    assert!(Drawing::parse("n 0 0 l 10 0 10 10 m 0 0 l 5 5 0 5", 1).is_empty());
    assert!(Drawing::parse("", 1).is_empty());
    assert!(Drawing::parse("m 0 0", 1).is_empty());
}

#[test]
fn numbers_pair_into_points_whatever_is_between_them() {
    // The x the `l` began is paired with a y after the next command.
    assert_eq!(
        edges_of("m 0 0 l 10 b 0", 1),
        Vec::<Edge>::new(),
        "a Bézier of one point draws nothing",
    );
    assert_eq!(
        edges_of("m 0 0 10 l 0 l 10 10", 1),
        closed(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]]),
    );
    // Commas and other letters are passed over, those of more than a byte
    // too, and spaces of any kind.
    assert_eq!(
        edges_of("m\t0,0 x l\n10,0;10,é10", 1),
        edges_of("m 0 0 l 10 0 10 10", 1),
    );
}

#[test]
fn numbers_are_cut_to_whole_ones_as_libass_cuts_them() {
    assert_eq!(
        edges_of("m 0.9 -0.9 l 10.7 +0 1e1 -1e1", 1),
        closed(&[[0.0, 0.0], [10.0, 0.0], [10.0, -10.0]]),
    );
    // Past what an i32 holds, the least there is.
    assert_eq!(
        edges_of("m 0 0 l 1e20 0 0 10", 1),
        closed(&[[0.0, 0.0], [i32::MIN as f32, 0.0], [0.0, 10.0]]),
    );
}

#[test]
fn a_scale_halves_coordinates_for_each_step_past_1() {
    assert_eq!(
        edges_of("m 0 0 l 40 0 40 40", 3),
        closed(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]]),
    );
    for scale in [-5, 0, 1] {
        assert_eq!(
            edges_of("m 0 0 l 4 0 4 4", scale),
            edges_of("m 0 0 l 4 0 4 4", 1)
        );
    }
}

#[test]
fn a_bezier_takes_three_points_from_the_one_before() {
    let edges = edges_of("m 0 0 b 0 10 10 10 10 0", 1);
    assert_eq!(edges[0][0], [0.0, 0.0]);
    assert_eq!(edges.last(), Some(&[[10.0, 0.0], [0.0, 0.0]]));
    assert!(edges.len() > 4, "cut into lines: {edges:?}");
    for pair in edges.windows(2) {
        assert_eq!(pair[0][1], pair[1][0]);
    }
    // Its middle, at 7.5 down, within a tenth of a pixel.
    let lowest = edges.iter().map(|[from, _]| from[1]).fold(0.0, f32::max);
    assert!((7.4..=7.5).contains(&lowest), "{lowest}");
    // Of fewer points, nothing; and a line from the pen, before one.
    assert!(Drawing::parse("m 0 0 b 10 10 20 20", 1).is_empty());
    assert_eq!(
        edges_of("m 0 0 b 10 0 l 10 10", 1),
        closed(&[[0.0, 0.0], [10.0, 10.0]]),
        "b's points then l's, each of its own command"
    );
}

/// The point `t` along the cubic Bézier through `points`, by de
/// Casteljau's halving.
fn de_casteljau(points: [[f32; 2]; 4], t: f32) -> [f32; 2] {
    let between = |a: [f32; 2], b: [f32; 2]| [0, 1].map(|i| a[i] + (b[i] - a[i]) * t);
    let [a, b, c, d] = points;
    let [ab, bc, cd] = [between(a, b), between(b, c), between(c, d)];
    between(between(ab, bc), between(bc, cd))
}

#[test]
fn a_bezier_is_cut_into_as_few_lines_as_keep_within_the_tolerance() {
    // Its control polygon bends by 10 at most: √(0.75 × 10 / 0.1), up.
    let points = [[0.0, 0.0], [10.0, 0.0], [20.0, 10.0], [20.0, 20.0]];
    assert_eq!(pieces(points, 0.1), 9);
    assert_eq!(pieces(points, 1.0), 3);
    let edges = edges_of("m 0 0 b 10 0 20 10 20 20", 1);
    assert_eq!(edges.len(), 10, "and the line back");
    for (k, [from, _]) in edges.iter().enumerate().take(9) {
        let on = de_casteljau(points, k as f32 / 9.0);
        assert!(
            (from[0] - on[0]).abs() < 1e-4 && (from[1] - on[1]).abs() < 1e-4,
            "{k}: {from:?} {on:?}"
        );
    }
}

#[test]
fn a_straight_bezier_is_one_line() {
    assert_eq!(
        edges_of("m 0 0 b 10 0 20 0 30 0 l 30 10", 1),
        closed(&[[0.0, 0.0], [30.0, 0.0], [30.0, 10.0]]),
    );
}

#[test]
fn b_splines_become_beziers_as_libass_works_them_out() {
    assert_eq!(
        from_spline([[0, 0], [30, 0], [30, 30], [0, 30]]),
        [[25, 5], [30, 10], [30, 20], [25, 25]],
    );
    // Thirds toward 0, halves down.
    assert_eq!(
        from_spline([[0, 0], [3, 0], [-3, 0], [0, 0]]),
        [[1, 0], [1, 0], [-1, 0], [-2, 0]],
    );
    let segments = |source: &str| Drawing::parse(source, 1).segments;
    assert_eq!(
        segments("m 0 0 s 30 0 30 30 0 30"),
        vec![
            Segment::Start([25.0, 5.0]),
            Segment::Cubic([[30.0, 10.0], [30.0, 20.0], [25.0, 25.0]]),
        ],
    );
    // `p` goes on with it.
    assert_eq!(
        segments("m 0 0 s 30 0 30 30 0 30 p 0 0"),
        segments("m 0 0 s 30 0 30 30 0 30 0 0"),
    );
    assert_eq!(segments("m 0 0 s 30 0 30 30 0 30 p 0 0").len(), 3);
}

#[test]
fn c_closes_a_b_spline_with_its_first_three_points() {
    let segments = Drawing::parse("m 0 0 s 30 0 30 30 0 30 c", 1).segments;
    assert_eq!(segments.len(), 5, "{segments:?}");
    assert_eq!(segments[0], Segment::Start([25.0, 5.0]));
    assert_eq!(
        segments[4],
        Segment::Cubic([[10.0, 0.0], [20.0, 0.0], [25.0, 5.0]]),
    );
    let mut edges = Vec::new();
    let bounds = None;
    Drawing { segments, bounds }.edges(|point| point, 0.1, &mut edges);
    assert_eq!(edges.last().map(|edge| edge[1]), Some([25.0, 5.0]));
    // Not before there are three points of it.
    assert_eq!(
        Drawing::parse("m 0 0 s 30 0 c 30 30", 1),
        Drawing::parse("m 0 0 s 30 0 30 30", 1),
    );
}

#[test]
fn points_go_where_the_map_puts_them_before_curves_are_cut() {
    let mut edges = Vec::new();
    Drawing::parse("m 0 0 l 10 0 10 10", 1).edges(
        |[x, y]| [x * 2.0 + 1.0, y * 3.0],
        0.1,
        &mut edges,
    );
    assert_eq!(edges, closed(&[[1.0, 0.0], [21.0, 0.0], [21.0, 30.0]]),);
    let pieces_at = |scale: f32| {
        let mut edges = Vec::new();
        Drawing::parse("m 0 0 b 0 10 10 10 10 0", 1).edges(
            |[x, y]| [x * scale, y * scale],
            0.1,
            &mut edges,
        );
        edges.len()
    };
    assert!(pieces_at(10.0) > pieces_at(1.0));
}

#[test]
fn a_drawing_of_many_curves_is_cut_into_no_more_than_the_most_edges() {
    // 3,000 curves, each bent enough to be cut into 150 lines.
    let curves: String = (0..3000)
        .map(|at| {
            format!(
                "b {} 1000 {} -1000 {} 0 ",
                at * 10 + 3,
                at * 10 + 6,
                at * 10 + 10
            )
        })
        .collect();
    let mut edges = Vec::new();
    Drawing::parse(&format!("m 0 0 {curves}"), 1).edges(|point| point, 0.1, &mut edges);
    assert!(edges.len() <= MOST_EDGES, "{}", edges.len());
    assert!(
        edges.len() > MOST_EDGES / 4,
        "cut more coarsely than it needs"
    );
    assert_eq!(edges.last().map(|edge| edge[1]), Some([0.0, 0.0]), "closed");
    // One within them is cut as finely as asked.
    let mut one = Vec::new();
    Drawing::parse("m 0 0 b 3 1000 6 -1000 10 0", 1).edges(|point| point, 0.1, &mut one);
    assert_eq!(one.len(), 151, "150 lines, and the one back");
}

#[test]
fn a_drawing_of_more_lines_than_the_most_edges_keeps_them_all() {
    let lines: String = (1..=MOST_EDGES + 10)
        .map(|at| format!("{at} {} ", at % 2))
        .collect();
    let mut edges = Vec::new();
    Drawing::parse(&format!("m 0 0 l {lines}"), 1).edges(|point| point, 0.1, &mut edges);
    assert_eq!(edges.len(), MOST_EDGES + 11);
}

#[test]
fn coverage_is_how_much_of_each_pixel_the_shape_covers() {
    let square = closed(&[[0.0, 0.0], [10.5, 0.0], [10.5, 10.0], [0.0, 10.0]]);
    assert_eq!(coverage(&square, 5.0, 5.0), 1.0);
    assert_eq!(coverage(&square, 10.0, 5.0), 0.5);
    for (x, y) in [(11.0, 5.0), (-1.0, 5.0), (5.0, 10.0), (5.0, -1.0)] {
        assert_eq!(coverage(&square, x, y), 0.0, "{x}, {y}");
    }
    // Half of those the diagonal crosses.
    let triangle = closed(&[[0.0, 0.0], [10.0, 0.0], [0.0, 10.0]]);
    assert!((coverage(&triangle, 5.0, 4.0) - 0.5).abs() < 1e-6);
    assert_eq!(coverage(&triangle, 4.0, 4.0), 1.0);
    assert_eq!(coverage(&triangle, 6.0, 4.0), 0.0);
}

#[test]
fn a_mask_covers_the_pixels_a_shape_ends_within_in_part() {
    // From halfway into the second column and row to halfway into the
    // fourth.
    let square = closed(&[[1.5, 1.5], [3.5, 1.5], [3.5, 3.5], [1.5, 3.5]]);
    let mask = coverage_mask(&square, [0, 0], (5, 5));
    #[rustfmt::skip]
    assert_eq!(mask, [
        0.0, 0.0, 0.0, 0.0, 0.0,
        0.0, 0.25, 0.5, 0.25, 0.0,
        0.0, 0.5, 1.0, 0.5, 0.0,
        0.0, 0.25, 0.5, 0.25, 0.0,
        0.0, 0.0, 0.0, 0.0, 0.0,
    ]);
}

#[test]
fn covered_twice_one_way_is_covered_and_opposite_ways_isnt() {
    let outer = closed(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]);
    let same = closed(&[[2.0, 2.0], [8.0, 2.0], [8.0, 8.0], [2.0, 8.0]]);
    let opposite = closed(&[[2.0, 2.0], [2.0, 8.0], [8.0, 8.0], [8.0, 2.0]]);
    let both = |inner: &[Edge]| [outer.as_slice(), inner].concat();
    assert_eq!(coverage(&both(&same), 5.0, 5.0), 1.0);
    assert_eq!(coverage(&both(&opposite), 5.0, 5.0), 0.0);
    assert_eq!(coverage(&both(&opposite), 1.0, 5.0), 1.0);
    assert_eq!(coverage(&opposite, 5.0, 5.0), 1.0, "whichever way round");
}

#[test]
fn an_edge_counts_where_it_crosses_the_row_by_its_direction() {
    let down = [[0.5, 0.0], [0.5, 4.0]];
    assert_eq!(right_of(down, 1.0, 1.0), 0.5);
    assert_eq!(right_of([down[1], down[0]], 1.0, 1.0), -0.5);
    assert_eq!(right_of(down, 1.0, 4.0), 0.0, "below it");
    assert_eq!(right_of(down, 1.0, 3.5), 0.25, "half the row");
    assert_eq!(right_of([[0.0, 1.0], [9.0, 1.0]], 1.0, 1.0), 0.0, "level");
    assert_eq!(right_of(down, 9.0, 1.0), 1.0, "all of a pixel");
}

#[test]
fn an_edge_that_hardly_moves_across_its_row_covers_as_much_as_its_middle_does() {
    // It moves a millionth of a pixel across the row, so the pixel left
    // of 1 is right of it as far as from its middle, 0.235_754_35.
    let edge = [[0.235_754_85, 0.0], [0.235_753_85, 1.0]];
    let covered = right_of(edge, 1.0, 0.0);
    assert!((covered - 0.764_245_6).abs() < 1e-6, "{covered}");
}

#[test]
fn bounds_are_around_the_points_the_pen_moves_and_lines_go_to() {
    let bounds = |source: &str, scale: i32| Drawing::parse(source, scale).bounds();
    assert_eq!(
        bounds("m 5 -5 l 10 0 10 20", 1),
        Some([5.0, -5.0, 10.0, 20.0])
    );
    // Moves count, those that draw nothing too.
    assert_eq!(
        bounds("m 0 0 l 10 0 10 10 m 30 40", 1),
        Some([0.0, 0.0, 30.0, 40.0])
    );
    assert_eq!(
        bounds("m 0 0 l 10 0 n -20 5 l 10 10", 1),
        Some([-20.0, 0.0, 10.0, 10.0])
    );
    assert_eq!(bounds("m 7 8", 1), Some([7.0, 8.0, 7.0, 8.0]));
    assert_eq!(bounds("", 1), None);
    assert_eq!(bounds("l 10 10", 1), None);
    // A scale divides them as it does the points.
    assert_eq!(
        bounds("m 0 0 l 40 0 40 -20", 3),
        Some([0.0, -5.0, 10.0, 0.0])
    );
}

#[test]
fn a_curves_bounds_are_around_the_points_it_is_drawn_toward() {
    let bounds = |source: &str| Drawing::parse(source, 1).bounds();
    // A Bézier's, past where it goes.
    assert_eq!(
        bounds("m 0 0 b 0 -10 10 -10 10 0"),
        Some([0.0, -10.0, 10.0, 0.0])
    );
    // A B-spline's own, not its Béziers'.
    assert_eq!(
        bounds("m 0 0 s 30 0 30 30 0 30"),
        Some([0.0, 0.0, 30.0, 30.0])
    );
    // Not those of a curve too short to draw.
    assert_eq!(
        bounds("m 0 0 l 10 10 b 50 50"),
        Some([0.0, 0.0, 10.0, 10.0])
    );
}

/// How many pixels' coverage `work` has a mask work out.
fn looked_at(work: impl FnOnce()) -> usize {
    LOOKED.with(|looked| looked.set(0));
    work();
    LOOKED.with(std::cell::Cell::get)
}

/// `mask`, of the box `width` wide from (`left`, `top`), is each pixel's
/// coverage by `edges`.
fn assert_covers_as_coverage_does(
    edges: &[Edge],
    mask: &[f32],
    [left, top]: [i64; 2],
    width: usize,
) {
    for (at, &covered) in mask.iter().enumerate() {
        let (x, y) = (
            (left + (at % width) as i64) as f32,
            (top + (at / width) as i64) as f32,
        );
        let expected = coverage(edges, x, y);
        assert!(
            (covered - expected).abs() < 1e-4,
            "at ({x}, {y}): {covered}, not {expected}"
        );
    }
}

/// A slanting edge across a wide box has each row's coverage worked out
/// only where it crosses the row, a few pixels, not the box's width.
#[test]
fn a_mask_works_out_each_row_where_an_edge_crosses_it() {
    let triangle = closed(&[[0.0, 0.0], [400.0, 200.0], [0.0, 200.0]]);
    let mut mask = Vec::new();
    let looked = looked_at(|| mask = coverage_mask(&triangle, [0, 0], (400, 200)));
    // Three pixels along each row the diagonal crosses, and two for the
    // side going down.
    assert!(looked <= 200 * (3 + 2), "{looked}");
    assert_covers_as_coverage_does(&triangle, &mask, [0, 0], 400);
    assert_eq!(mask[199 * 400 + 10], 1.0);
    assert_eq!(mask[10 * 400 + 390], 0.0);
}

/// Edges out of the box, level, or so nearly level they cross a row from
/// one end of it to the other, cover as they would pixel by pixel.
#[test]
fn a_mask_covers_as_coverage_does_where_edges_go_out_or_lie_level() {
    let shapes = [
        // Out left, right, above and below.
        closed(&[[-50.0, -10.0], [90.0, 5.5], [30.0, 60.0], [-20.0, 25.0]]),
        // A level side, and one nearly level across 70 pixels of a row.
        closed(&[[2.0, 3.0], [60.0, 3.0], [72.0, 3.4], [2.0, 20.0]]),
        // Wholly left of it, wholly right.
        closed(&[[-40.0, 2.0], [-5.0, 2.0], [-5.0, 9.0]]),
        closed(&[[70.0, 2.0], [90.0, 2.0], [90.0, 9.0]]),
    ];
    for (at, shape) in shapes.iter().enumerate() {
        let mask = coverage_mask(shape, [-2, 1], (64, 24));
        assert_eq!(mask.len(), 64 * 24);
        assert_covers_as_coverage_does(shape, &mask, [-2, 1], 64);
        // Wholly out of it, a shape covers none of it, its sides crossing
        // a row either way.
        if at >= 2 {
            assert!(mask.iter().all(|&covered| covered == 0.0), "shape {at}");
        }
    }
}

/// 3,000 curves, each bent enough to be cut into 256 lines.
fn sharp_curves() -> String {
    (0..3000)
        .map(|at| {
            format!(
                "b {} 100000 {} -100000 {} 0 ",
                at * 10 + 3,
                at * 10 + 6,
                at * 10 + 10
            )
        })
        .collect()
}

/// A drawing of many curves is cut no further once past the most edges,
/// never holding many more than that, and is cut more coarsely from there
/// till it's within them, as it would be were it cut whole each time.
#[test]
fn a_drawing_past_the_most_edges_is_cut_no_further() {
    let drawing = Drawing::parse(&format!("m 0 0 {}", sharp_curves()), 1);
    let mut edges = Vec::new();
    drawing.edges(|point| point, 0.1, &mut edges);
    assert!(
        edges.capacity() <= 2 * MOST_EDGES,
        "held {}",
        edges.capacity()
    );

    let mut tolerance = 0.1;
    let whole = loop {
        let mut whole = Vec::new();
        assert!(drawing.cut(&|point| point, tolerance, &mut whole, usize::MAX));
        if whole.len() <= MOST_EDGES {
            break whole;
        }
        assert!(whole.len() > 3000 * 2, "cut finer than lines");
        tolerance *= 4.0;
    };
    assert_eq!(edges, whole);
}

/// Lines past the most edges, then a curve: the curve's cut more
/// coarsely, to one line, and the lines all kept; drawn after other
/// edges, those are kept as they were.
#[test]
fn lines_past_the_most_edges_then_a_curve_cut_the_curve_to_one_line() {
    let lines: String = (1..=MOST_EDGES + 10)
        .map(|at| format!("{at} {} ", at % 2))
        .collect();
    let source = format!("m 0 0 l {lines} b 0 100000 0 -100000 0 50");
    let mut edges = vec![[[7.0, 7.0], [8.0, 8.0]]];
    Drawing::parse(&source, 1).edges(|point| point, 0.1, &mut edges);
    assert_eq!(edges[0], [[7.0, 7.0], [8.0, 8.0]], "those before");
    assert_eq!(
        edges.len(),
        1 + MOST_EDGES + 10 + 2,
        "the lines, the curve, and the one back"
    );
    let end = [(MOST_EDGES + 10) as f32, ((MOST_EDGES + 10) % 2) as f32];
    assert_eq!(edges[edges.len() - 2], [end, [0.0, 50.0]]);
}

/// The most edges are a drawing's own: one drawn after as many of other
/// drawings is cut as finely as asked.
#[test]
fn the_most_edges_are_a_drawings_own() {
    let mut edges = vec![[[7.0, 7.0], [8.0, 8.0]]; MOST_EDGES];
    Drawing::parse("m 0 0 b 3 1000 6 -1000 10 0", 1).edges(|point| point, 0.1, &mut edges);
    assert_eq!(edges.len() - MOST_EDGES, 151, "150 lines, and the one back");
}
