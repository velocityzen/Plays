use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Sound for each of these seconds, at these speeds.
fn pace(runs: &[(f64, f64)]) -> Pace {
    let mut pace = Pace::new();
    for &(seconds, speed) in runs {
        pace.played(seconds, speed);
    }
    pace
}

#[test]
fn the_last_of_the_sound_is_as_much_as_it_was_fast() {
    let pace = pace(&[(1.0, 1.0), (0.5, 4.0), (0.25, 1.0)]);
    for (seconds, media, speed) in [
        (0.0, 0.0, 1.0),
        (0.25, 0.25, 1.0),
        (0.5, 1.25, 4.0),
        (0.75, 2.25, 4.0),
        (1.0, 2.5, 1.0),
        (1.75, 3.25, 1.0),
        // Before all that's known.
        (2.75, 5.25, 2.0),
    ] {
        assert_eq!(pace.last(seconds, 2.0), (media, speed), "{seconds} s");
    }
}

#[test]
fn with_nothing_known_all_was_at_the_speed_given() {
    let mut pace = pace(&[(1.0, 4.0)]);
    pace.clear();
    assert_eq!(pace.last(0.5, 1.5), (0.75, 1.5));
    pace.played(0.0, 4.0);
    assert_eq!(pace.last(0.5, 1.5), (0.75, 1.5));
}

/// A mix in which nothing was written says nothing about what is heard.
#[test]
fn no_sound_at_any_speed_changes_nothing() {
    let mut pace = pace(&[(1.0, 4.0)]);
    for index in 0..10 * RUNS {
        pace.played(0.0, 1.0 + index as f64);
    }
    assert_eq!(pace.last(1.0, 1.0), (4.0, 4.0));
}

/// However often the speed changes, it keeps no more than it has room for.
#[test]
fn it_never_grows() {
    let mut pace = Pace::new();
    let room = pace.runs.capacity();
    for index in 0..10 * RUNS {
        pace.played(0.01, if index % 2 == 0 { 1.0 } else { 4.0 });
    }
    assert_eq!((pace.runs.len(), pace.runs.capacity()), (RUNS, room));
    assert_eq!(pace.last(0.01, 1.0), (0.04, 4.0));
}

/// Split at any point, the parts are as much of the media as the whole.
#[hegel::test]
fn longer_ago_is_never_less(tc: TestCase) {
    let runs = tc.draw(
        gs::vecs(gs::tuples!(
            gs::floats::<f64>().min_value(0.0).max_value(1.0),
            gs::floats::<f64>().min_value(0.25).max_value(4.0)
        ))
        .max_size(20),
    );
    let pace = pace(&runs);
    let seconds = || gs::floats::<f64>().min_value(0.0).max_value(20.0);
    let (a, b) = (tc.draw(seconds()), tc.draw(seconds()));
    let (less, more) = (a.min(b), a.max(b));
    let between = pace.last(more, 1.0).0 - pace.last(less, 1.0).0;
    let long = more - less;
    assert!(between >= 0.25 * long - 1e-9, "{between} in {long} s");
    assert!(between <= 4.0 * long + 1e-9, "{between} in {long} s");
}
