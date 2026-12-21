use super::*;

fn close(a: f32, b: f32, within: f32) -> bool {
    (a - b).abs() <= within
}

/// `detail` readied for a `width` × `height` picture whose differences are
/// `difference(x, y)`.
fn readied(width: usize, height: usize, difference: impl Fn(usize, usize) -> f32 + Sync) -> Detail {
    let mut detail = Detail::default();
    detail.ready(width, height, crate::WHOLE_PICTURE, |y, row| {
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
    detail.ready(0, 3, crate::WHOLE_PICTURE, |_, _| panic!("no rows to fill"));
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
        detail.ready(8, 6, crate::WHOLE_PICTURE, |y, row| {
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

/// `detail` readied for a `width` × `height` picture of these differences,
/// the picture filling `picture`'s part of it.
fn readied_within(
    width: usize,
    height: usize,
    picture: [f32; 4],
    difference: impl Fn(usize, usize) -> f32 + Sync,
) -> Detail {
    let mut detail = Detail::default();
    detail.ready(width, height, picture, |y, row| {
        for (x, d) in row.iter_mut().enumerate() {
            *d = difference(x, y);
        }
    });
    detail
}

#[test]
fn bars_take_the_differences_of_the_pictures_edges_so_they_change_none_of_it() {
    // A 20 × 12 frame, bars of 3 rows above the picture, 2 below, 4
    // columns left and 1 right.
    let (width, height) = (20, 12);
    let picture = [4.0 / 20.0, 3.0 / 12.0, 19.0 / 20.0, 10.0 / 12.0];
    let inside = |x: usize, y: usize| ((x * 7 + y * 13) % 11) as f32 / 10.0 - 0.5;
    let in_picture = |x: usize, y: usize| (4..19).contains(&x) && (3..10).contains(&y);
    let framed = |bars: f32| {
        readied_within(width, height, picture, move |x, y| {
            if in_picture(x, y) { inside(x, y) } else { bars }
        })
    };
    let (bright, dark) = (framed(1.0), framed(-1.0));
    // The picture alone, cropped out of its frame.
    let alone = readied(15, 7, |x, y| inside(x + 4, y + 3));
    for y in 3..10 {
        let (bright, dark) = (bright.rows(y).expect("a row"), dark.rows(y).expect("a row"));
        for x in 4..19 {
            assert_eq!(bright.at(x), dark.at(x), "({x}, {y})");
            let blur = blur_at(&alone, x - 4, y - 3);
            assert!(close(bright.at(x)[0], blur, 1e-6), "({x}, {y})");
        }
    }
    // Read as the rest of the frame, bars change the picture's edges.
    let unheld = |bars: f32| {
        readied(width, height, move |x, y| {
            if in_picture(x, y) { inside(x, y) } else { bars }
        })
    };
    let (bright, dark) = (unheld(1.0), unheld(-1.0));
    assert!(blur_at(&bright, 4, 3) > blur_at(&dark, 4, 3) + 0.1);
}

#[test]
fn a_picture_is_held_within_its_frame_one_pixel_at_least() {
    assert_eq!(held_within(crate::WHOLE_PICTURE, 8, 6), [0, 0, 8, 6]);
    assert_eq!(held_within([-0.5, -1.0, 2.0, 1.5], 8, 6), [0, 0, 8, 6]);
    assert_eq!(held_within([0.25, 0.5, 0.75, 1.0], 8, 6), [2, 3, 6, 6]);
    // A picture of none is a pixel at its left and top.
    assert_eq!(held_within([0.5, 0.5, 0.5, 0.5], 8, 6), [4, 3, 5, 4]);
    assert_eq!(held_within([1.0, 1.0, 1.0, 1.0], 8, 6), [7, 5, 8, 6]);
    assert_eq!(held_within([f32::NAN; 4], 8, 6), [0, 0, 1, 1]);
}
