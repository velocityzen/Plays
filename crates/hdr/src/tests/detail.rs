use super::*;

fn close(a: f32, b: f32, within: f32) -> bool {
    (a - b).abs() <= within
}

/// `detail` readied for a `width` × `height` picture whose differences are
/// `difference(x, y)`.
fn readied(width: usize, height: usize, difference: impl Fn(usize, usize) -> f32 + Sync) -> Detail {
    let mut detail = Detail::default();
    detail.ready(width, height, |y, row| {
        for (x, d) in row.iter_mut().enumerate() {
            *d = difference(x, y);
        }
    });
    detail
}

/// The blur at `(x, y)`.
fn blur_at(detail: &Detail, x: usize, y: usize) -> f32 {
    detail.rows(y).expect("a row of the picture").at(x)[0]
}

#[test]
fn the_blurs_weights_are_a_gaussians_of_two_pixels_each_summing_to_1() {
    for weights in [&DETAIL_ACROSS[..], &DETAIL_DOWN[..]] {
        let sum = weights[0] + 2.0 * weights[1..].iter().sum::<f32>();
        assert!(close(sum, 1.0, 1e-6), "{weights:?}: {sum}");
        for (k, w) in weights.iter().enumerate() {
            let gaussian = (-((k * k) as f32) / 8.0).exp();
            assert!(close(w / weights[0], gaussian, 1e-6), "{k}: {w}");
        }
    }
    assert_eq!(DETAIL_ACROSS.len(), 6, "11 taps across");
    assert_eq!(DETAIL_DOWN.len(), 3, "5 taps down");
}

#[test]
fn a_point_blurs_into_the_weights_across_times_those_down() {
    let (width, height) = (31, 15);
    let detail = readied(width, height, |x, y| f32::from(x == 15 && y == 7));
    for y in 0..height {
        for x in 0..width {
            let (dx, dy) = (x.abs_diff(15), y.abs_diff(7));
            let want = if dx < 6 && dy < 3 {
                DETAIL_ACROSS[dx] * DETAIL_DOWN[dy]
            } else {
                0.0
            };
            assert!(close(blur_at(&detail, x, y), want, 1e-7), "({x}, {y})");
        }
    }
}

#[test]
fn a_flat_picture_blurs_into_itself_and_its_edges_are_held() {
    let detail = readied(9, 4, |_, _| 0.25);
    for y in 0..4 {
        for x in 0..9 {
            assert!(close(blur_at(&detail, x, y), 0.25, 1e-6), "({x}, {y})");
        }
    }
    // The first column alone: its blur there takes it for each tap past
    // the edge.
    let detail = readied(20, 5, |x, _| f32::from(x == 0));
    let held = DETAIL_ACROSS[0] + DETAIL_ACROSS[1..].iter().sum::<f32>();
    assert!(close(blur_at(&detail, 0, 2), held, 1e-6));
    assert!(close(blur_at(&detail, 5, 2), DETAIL_ACROSS[5], 1e-6));
    assert_eq!(blur_at(&detail, 6, 2), 0.0);
    // The top row alone, down.
    let detail = readied(3, 10, |_, y| f32::from(y == 0));
    let held = DETAIL_DOWN[0] + DETAIL_DOWN[1..].iter().sum::<f32>();
    assert!(close(blur_at(&detail, 1, 0), held, 1e-6));
    assert_eq!(blur_at(&detail, 1, 3), 0.0);
}

#[test]
fn a_flat_blur_keeps_all_its_detail_and_a_steep_one_none() {
    assert_eq!(kept([0.1; 4]), 1.0);
    // Central differences of 0.1 and 0: slopes of 0.05, weighed by 4.
    assert!(close(kept([0.0, 0.1, 0.3, 0.3]), 1.0 - 0.2, 1e-6));
    assert!(close(kept([0.0, 0.1, 0.0, 0.1]), 1.0 - 0.4, 1e-6));
    assert_eq!(kept([0.0, 1.0, 0.0, 0.0]), 0.0, "an edge keeps none");
    // Either way round.
    assert_eq!(kept([0.0, 0.1, 0.3, 0.3]), kept([0.1, 0.0, 0.3, 0.3]));
}

#[test]
fn a_row_reads_its_neighbors_for_the_edge_mask_held_at_the_pictures_edges() {
    let detail = readied(4, 3, |x, y| (x + 10 * y) as f32 * 0.01);
    let rows = detail.rows(1).expect("the middle row");
    let [blurred, kept_there] = rows.at(2);
    assert_eq!(blurred, blur_at(&detail, 2, 1));
    let around = [
        blur_at(&detail, 1, 1),
        blur_at(&detail, 3, 1),
        blur_at(&detail, 2, 0),
        blur_at(&detail, 2, 2),
    ];
    assert_eq!(kept_there, kept(around));
    // At a corner, the pixel itself stands in for those past the edge.
    let [corner, kept_corner] = detail.rows(0).expect("the top row").at(0);
    let around = [
        corner,
        blur_at(&detail, 1, 0),
        corner,
        blur_at(&detail, 0, 1),
    ];
    assert_eq!(kept_corner, kept(around));
    // Past the row's end, none.
    assert_eq!(rows.at(4), [0.0; 2]);
}

#[test]
fn rows_are_none_until_readied_after_its_forgotten_or_past_the_picture() {
    let mut detail = Detail::default();
    assert!(detail.rows(0).is_none(), "never readied");
    detail = readied(4, 3, |_, _| 0.1);
    assert!(detail.rows(2).is_some());
    assert!(detail.rows(3).is_none(), "past its bottom");
    detail.forget();
    assert!(detail.rows(0).is_none(), "forgotten");
    // A picture of no pixels leaves it unready.
    detail.ready(0, 3, |_, _| panic!("no rows to fill"));
    assert!(detail.rows(0).is_none());
}

#[test]
fn a_row_that_writes_less_has_none_of_the_row_before() {
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .expect("a thread");
    let mut detail = Detail::default();
    pool.install(|| {
        detail.ready(8, 6, |y, row| {
            if y % 2 == 0 {
                row.fill(1.0);
            }
        })
    });
    for y in (1..6).step_by(2) {
        let row = &detail.across[y * 8..][..8];
        assert_eq!(row, [0.0; 8], "row {y}");
    }
}
