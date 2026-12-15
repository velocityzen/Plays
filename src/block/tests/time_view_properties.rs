use std::time::{Duration, SystemTime};

use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::media::chapters;
use crate::settings::{TimeDuration, TimePrecision};

/// A time of any size up to 2 to the `most`: as often a moment as days.
fn sized(tc: &TestCase, most: i32) -> f64 {
    let size = 2_f64.powi(tc.draw(gs::integers::<i32>().min_value(-20).max_value(most)));
    size * tc.draw(gs::floats::<f64>().min_value(1.0).max_value(2.0))
}

/// Wherever a file is said to be, however long, as a device cast to may
/// say, at any speed it plays: the time says it, then when it ends if
/// asked and only while that's still to come and a clock can tell it,
/// then the chapter it's in if it has several.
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
        ends: tc.draw(gs::booleans()),
    };
    // Chapters starting anywhere, one often where the file is, some named.
    let mut starts = tc.draw(gs::vecs(hegel::one_of!(gs::just(position), any())).max_size(4));
    starts.sort_by(f64::total_cmp);
    let chapters: Vec<Chapter> = starts
        .iter()
        .map(|&start| Chapter {
            start,
            end: start,
            title: tc.draw(gs::optional(gs::text())),
        })
        .collect();
    let label = time_label(&place, shown, &chapters);
    let plain = time_label(
        &place,
        TimeShown {
            ends: false,
            ..shown
        },
        &[],
    );
    let ends = ends_at(&place);
    let ending = match ends.filter(|_| shown.ends) {
        Some(ends) => format!("{plain} · ends {}", time::of_day(ends)),
        None => plain.clone(),
    };
    let chapter = chapters::at(&chapters, position)
        .filter(|_| chapters.len() > 1)
        .map(|index| chapters[index].name(index));
    match chapter {
        Some(name) => assert_eq!(label, format!("{ending} · {name}")),
        None => assert_eq!(label, ending),
    }
    assert!(!plain.contains("ends"), "{plain}");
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
