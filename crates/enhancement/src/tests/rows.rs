use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

#[test]
fn each_row_is_given_its_own_y_once_the_last_short() {
    // Many rows to a band, over a few bands, the last row three short.
    let (row_len, height) = (5, 300);
    let mut pixels = vec![usize::MAX; row_len * height - 3];
    let bands = AtomicUsize::new(0);
    in_rows_with(
        &mut pixels,
        row_len,
        || bands.fetch_add(1, Ordering::Relaxed),
        |_, y, row| row.fill(y),
    );
    for (y, row) in pixels.chunks(row_len).enumerate() {
        assert!(row.iter().all(|&at| at == y), "row {y}: {row:?}");
    }
    assert_eq!(pixels.len() % row_len, 2);
    let bands = bands.into_inner();
    assert!((1..=MOST_BANDS).contains(&bands), "{bands} bands");
}

#[test]
fn a_band_keeps_what_it_made_from_row_to_row() {
    let row_len = 2;
    let mut pixels = vec![0usize; row_len * 200];
    // Each row after the first in its band sees the one before it.
    in_rows_with(
        &mut pixels,
        row_len,
        || None,
        |before: &mut Option<usize>, y, row| {
            row.fill(before.map_or(y, |before| before + 1));
            *before = Some(y);
        },
    );
    for (y, row) in pixels.chunks(row_len).enumerate() {
        assert_eq!(row, [y, y], "row {y}");
    }
}

#[test]
fn shares_rows_out_over_the_pool_it_runs_in() {
    let one = rayon::ThreadPoolBuilder::new()
        .num_threads(1)
        .build()
        .unwrap();
    let bands = AtomicUsize::new(0);
    let mut pixels = vec![0u8; 4 * 1000];
    one.install(|| {
        in_rows_with(
            &mut pixels,
            4,
            || bands.fetch_add(1, Ordering::Relaxed),
            |_, _, _| {},
        );
    });
    assert_eq!(bands.into_inner(), 1, "one thread, one band");
}

#[test]
fn makes_rows_each_filled_in() {
    let made = rows(3, 4, |y, row: &mut [u16]| row.fill(y as u16 * 10));
    assert_eq!(made, [0, 0, 0, 10, 10, 10, 20, 20, 20, 30, 30, 30]);
}

#[test]
fn runs_over_nothing_where_there_are_no_rows() {
    let ran = AtomicUsize::new(0);
    let row = |_: &mut (), _, _: &mut [u8]| {
        ran.fetch_add(1, Ordering::Relaxed);
    };
    in_rows_with(&mut [], 4, || (), row);
    in_rows_with(&mut [1, 2, 3], 0, || (), row);
    assert_eq!(ran.into_inner(), 0);
    assert!(rows::<u8>(4, 0, |_, _| {}).is_empty());
}
