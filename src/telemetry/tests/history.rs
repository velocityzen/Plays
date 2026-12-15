use std::time::{Duration, Instant};

use super::*;

fn seconds(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

/// The value it noted last, looked at a minute after `start`.
fn latest(history: &History, start: Instant) -> Option<f64> {
    history
        .minute(start + seconds(60))
        .last()
        .map(|(_, value)| value)
}

#[test]
fn a_value_noted_is_the_latest_and_the_peak_till_a_greater_one() {
    let start = Instant::now();
    let mut history = History::default();
    assert_eq!(
        (latest(&history, start), history.peak(), history.most()),
        (None, None, None)
    );
    history.note(start, 3.);
    assert_eq!(
        (latest(&history, start), history.peak()),
        (Some(3.), Some(3.))
    );
    history.note(start + seconds(1), 5.);
    history.note(start + seconds(2), 4.);
    assert_eq!(
        (latest(&history, start), history.peak(), history.most()),
        (Some(4.), Some(5.), Some(5.))
    );
}

#[test]
fn its_minute_has_each_value_with_how_long_ago_it_was() {
    let start = Instant::now();
    let mut history = History::default();
    history.note(start, 1.);
    history.note(start + seconds(20), 2.);
    history.note(start + seconds(60), 3.);
    let minute: Vec<_> = history.minute(start + seconds(60)).collect();
    assert_eq!(
        minute,
        [(seconds(60), 1.), (seconds(40), 2.), (seconds(0), 3.)]
    );
    // Looked at later, those more than a minute before then are left out.
    let later: Vec<_> = history.minute(start + seconds(70)).collect();
    assert_eq!(later, [(seconds(50), 2.), (seconds(10), 3.)]);
}

#[test]
fn values_more_than_a_minute_old_are_forgotten_but_the_peak_stays() {
    let start = Instant::now();
    let mut history = History::default();
    history.note(start, 9.);
    history.note(start + seconds(30), 2.);
    history.note(start + seconds(61), 1.);
    assert_eq!(history.most(), Some(2.));
    assert_eq!(history.peak(), Some(9.));
    let minute: Vec<_> = history.minute(start + seconds(61)).collect();
    assert_eq!(minute, [(seconds(31), 2.), (seconds(0), 1.)]);
}

#[test]
fn a_value_that_is_no_number_or_noted_before_the_latest_is_passed_over() {
    let start = Instant::now();
    let mut history = History::default();
    history.note(start + seconds(5), 1.);
    history.note(start + seconds(6), f64::NAN);
    history.note(start, 7.);
    assert_eq!(
        (latest(&history, start), history.peak()),
        (Some(1.), Some(1.))
    );
    assert_eq!(history.minute(start + seconds(6)).count(), 1);
}
