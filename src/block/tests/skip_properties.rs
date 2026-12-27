use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// A length up to two minutes, and a time in it.
fn played(tc: &TestCase) -> (f64, f64) {
    let duration = tc.draw(gs::floats::<f64>().min_value(0.).max_value(120.));
    let position = tc.draw(gs::floats::<f64>().min_value(0.).max_value(duration));
    (duration, position)
}

#[hegel::test]
fn any_countdown_is_of_a_video_over_a_minute_in_its_last_15_seconds(tc: TestCase) {
    let (duration, position) = played(&tc);
    let left = duration - position;
    match last_seconds(position, duration, false) {
        Some(Skip::Next {
            countdown: Some(counted),
        }) => {
            assert_eq!(counted, left);
            assert!(duration > MIN_DURATION && left > 0. && left <= COUNTDOWN);
            assert!((1..=15).contains(&seconds(left)), "{left} s left");
            assert!(ring(left) > 0. && ring(left) <= 1.);
        }
        Some(other) => panic!("not called off: {other:?}"),
        None => assert!(duration <= MIN_DURATION || left <= 0. || left > COUNTDOWN),
    }
    // Called off, Next Episode shows wherever the countdown would, and at
    // the end, not counting.
    let called_off = last_seconds(position, duration, true);
    assert!(matches!(
        called_off,
        None | Some(Skip::Next { countdown: None })
    ));
    assert_eq!(
        called_off.is_some(),
        duration > MIN_DURATION && left <= COUNTDOWN
    );
}

#[hegel::test]
fn the_countdown_never_goes_back_up_as_it_plays(tc: TestCase) {
    let (duration, earlier) = played(&tc);
    let later = tc.draw(gs::floats::<f64>().min_value(earlier).max_value(duration));
    let (before, after) = (duration - earlier, duration - later);
    assert!(seconds(after) <= seconds(before));
    assert!(ring(after) <= ring(before));
}
