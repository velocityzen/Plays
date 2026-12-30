use std::time::Duration;

use super::*;

/// The refreshes noted at each of `times`, in milliseconds, and what each
/// says of how long one lasts, in milliseconds.
fn noted(refreshes: &mut Refreshes, start: Instant, times: &[f64]) -> Vec<Option<f64>> {
    (times.iter())
        .map(|ms| refreshes.note(start + Duration::from_secs_f64(ms / 1000.0)))
        .map(|length| length.map(|seconds| (seconds * 1e5).round() / 100.0))
        .collect()
}

#[test]
fn a_refresh_lasts_as_long_as_the_middle_of_those_its_frames_were_drawn_for_lately() {
    let (mut refreshes, start) = (Refreshes::default(), Instant::now());
    assert_eq!(noted(&mut refreshes, start, &[0.0]), [None], "one alone");
    // 120 Hz, a refresh missed among them.
    let mut times: Vec<f64> = (1..=10).map(|refresh| f64::from(refresh) * 8.33).collect();
    times.push(12.0 * 8.33);
    let lengths = noted(&mut refreshes, start, &times);
    assert_eq!(lengths, [Some(8.33); 11]);
    // On a 60 Hz screen from then on, after a gap: once most of those it
    // knows are that screen's.
    let times: Vec<f64> = (0..=8)
        .map(|refresh| 600.0 + f64::from(refresh) * 16.67)
        .collect();
    let lengths = noted(&mut refreshes, start, &times);
    assert_eq!((lengths[0], lengths[1]), (None, Some(8.33)));
    assert_eq!(lengths[8], Some(16.67));
}

#[test]
fn a_gap_in_drawing_or_two_screens_refreshing_at_once_isnt_how_long_a_refresh_lasts() {
    let (mut refreshes, start) = (Refreshes::default(), Instant::now());
    let lengths = noted(&mut refreshes, start, &[0.0, 500.0, 501.0, 509.33]);
    assert_eq!(lengths, [None, None, None, Some(8.33)]);
}

#[test]
fn a_refresh_noted_out_of_turn_is_passed_over_and_those_after_it_count_from_the_last() {
    let (mut refreshes, start) = (Refreshes::default(), Instant::now());
    let lengths = noted(&mut refreshes, start, &[0.0, 8.33, 4.0, 16.66]);
    assert_eq!(lengths, [None, Some(8.33), None, Some(8.33)]);
}
