use std::time::{Duration, SystemTime};

use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::settings::{TimeDuration, TimePrecision};

/// A time of any size up to 2 to the `most`: as often a moment as days.
fn sized(tc: &TestCase, most: i32) -> f64 {
    let size = 2_f64.powi(tc.draw(gs::integers::<i32>().min_value(-20).max_value(most)));
    size * tc.draw(gs::floats::<f64>().min_value(1.0).max_value(2.0))
}

/// Wherever a file is said to be, however long, as a device cast to may
/// say, at any speed it plays: the time says it, and when it ends only
/// while that's still to come and a clock can tell it.
#[hegel::test(test_cases = 300)]
fn the_time_is_said_wherever_a_file_is_said_to_be(tc: TestCase) {
    let any = || gs::floats::<f64>().min_value(0.0).max_value(f64::MAX);
    let speed = tc.draw(gs::floats::<f64>().min_value(0.0625).max_value(16.0));
    let position = if tc.draw(gs::booleans()) {
        tc.draw(any())
    } else {
        sized(&tc, 40)
    };
    // How long it is: any time, or where it is and as long again as it
    // plays for a while of any size, or to where clocks stop counting.
    let duration = match tc.draw(gs::integers::<u8>().max_value(3)) {
        0 => None,
        1 => Some(tc.draw(any())),
        2 => Some(position + speed * sized(&tc, 90)),
        _ => {
            let wall = tc.draw(gs::sampled_from(vec![
                (i64::MAX - (1 << 41)) as f64,
                i64::MAX as f64,
                1.5 * i64::MAX as f64,
                u64::MAX as f64,
                2.0 * u64::MAX as f64,
            ]));
            Some(position + speed * wall)
        }
    };
    let place = Place {
        position,
        duration,
        rate: tc.draw(gs::optional(
            gs::floats::<f64>().min_value(1.0).max_value(1000.0),
        )),
        speed,
        now: SystemTime::UNIX_EPOCH
            + Duration::from_secs(tc.draw(gs::integers::<u64>().max_value(1 << 40))),
    };
    let shown = TimeShown {
        precision: tc.draw(gs::sampled_from(vec![
            TimePrecision::Seconds,
            TimePrecision::Frames,
            TimePrecision::Milliseconds,
        ])),
        duration: tc.draw(gs::sampled_from(vec![
            TimeDuration::Total,
            TimeDuration::Left,
        ])),
        ends: true,
    };
    let label = time_label(&place, shown, &[]);
    let ends = ends_at(&place);
    assert_eq!(label.contains("ends"), ends.is_some(), "{label}");
    if let Some(ends) = ends {
        assert!(
            place
                .duration
                .is_some_and(|duration| duration > place.position),
            "{label}"
        );
        assert!(ends > place.now, "{label}");
    }
}
