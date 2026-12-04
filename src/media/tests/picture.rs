use std::collections::HashSet;
use std::sync::Mutex;

use super::*;

#[test]
fn rows_are_made_by_threads_kept_for_them() {
    let seen = Mutex::new(HashSet::new());
    for _ in 0..20 {
        let made = rows(4, 1024, |y, out: &mut [u8]| {
            seen.lock().unwrap().insert(thread::current().id());
            out.fill(y as u8);
        });
        assert!(
            made.chunks(4)
                .enumerate()
                .all(|(y, row)| row == [y as u8; 4])
        );
    }
    let threads = seen.into_inner().unwrap().len();
    let kept = pool().map_or(0, rayon::ThreadPool::current_num_threads);
    assert!(threads <= kept + 1, "{threads} threads for 20 frames");
}

#[test]
fn runs_over_a_last_row_shorter_than_the_rest() {
    // 200 rows of 3, in bands, the last only 1 long, as a frame's plane's
    // last row is.
    let mut pixels = vec![0u8; 3 * 199 + 1];
    let seen = Mutex::new(Vec::new());
    in_rows(&mut pixels, 3, |y, row| {
        seen.lock().unwrap().push((y, row.len()));
        row.fill(y as u8);
    });
    let mut seen = seen.into_inner().unwrap();
    seen.sort_unstable();
    let expected: Vec<_> = (0..200)
        .map(|y| (y, if y == 199 { 1 } else { 3 }))
        .collect();
    assert_eq!(seen, expected);
    assert!(
        pixels
            .chunks(3)
            .enumerate()
            .all(|(y, row)| row.iter().all(|&pixel| pixel == y as u8))
    );
}

#[test]
fn what_a_band_keeps_is_made_once_for_its_rows_in_order() {
    let mut pixels = vec![0u32; 2 * 1000];
    let made = Mutex::new(0);
    in_rows_with(
        &mut pixels,
        2,
        || {
            *made.lock().unwrap() += 1;
            Vec::new()
        },
        |kept: &mut Vec<usize>, y, row| {
            // Each band's rows one after another.
            assert!(
                kept.last().is_none_or(|&last| last + 1 == y),
                "{kept:?} {y}"
            );
            kept.push(y);
            row.fill(y as u32);
        },
    );
    let made = made.into_inner().unwrap();
    let bands = pool().map_or(1, rayon::ThreadPool::current_num_threads);
    assert!((1..=bands).contains(&made), "made {made} times");
    assert!(
        pixels
            .chunks(2)
            .enumerate()
            .all(|(y, row)| row == [y as u32; 2])
    );
}

#[test]
fn gamma_keeps_black_and_white() {
    for gamma in [0.5, 1.0, 1.4, 2.0] {
        let table = gamma_table(gamma);
        assert_eq!((table[0], table[255]), (0, 255));
    }
    assert_eq!(gamma_table(1.0), std::array::from_fn(|i| i as u8));
    // Above 1 lifts the middle, below 1 sinks it.
    assert!(gamma_table(1.5)[128] > 150);
    assert!(gamma_table(0.67)[128] < 100);
}

/// A thread converting as a look of its own says sees that, and only for
/// as long: another sees every player's.
#[test]
fn a_thread_looks_as_its_own_look_says_while_it_does() {
    let own = Look {
        gamma: [1.25, 0.8],
        video_tone_mapping: true,
    };
    let seen = looking(own, || {
        let elsewhere = thread::spawn(|| OWN_LOOK.get()).join().unwrap();
        ([gamma(false), gamma(true)], video_tone_mapping(), elsewhere)
    });
    assert_eq!(seen, ([1.25, 0.8], true, None));
    assert_eq!(OWN_LOOK.get(), None);
}
