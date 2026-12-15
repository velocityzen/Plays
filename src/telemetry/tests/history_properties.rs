use std::time::{Duration, Instant};

use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Values noted at times drawn from a start, each with how far from the
/// start, in milliseconds: in turn, or earlier than the one before.
fn noted(tc: &TestCase) -> Vec<(u64, f64)> {
    tc.draw(
        gs::vecs(hegel::tuples!(
            gs::integers::<u64>().max_value(600_000),
            gs::floats::<f64>().allow_nan(true).allow_infinity(true)
        ))
        .max_size(50),
    )
}

/// Those `History` takes: numbers, none before the latest taken.
fn taken(noted: &[(u64, f64)]) -> Vec<(u64, f64)> {
    let mut taken: Vec<(u64, f64)> = Vec::new();
    for &(at, value) in noted {
        if !value.is_nan() && taken.last().is_none_or(|&(latest, _)| at >= latest) {
            taken.push((at, value));
        }
    }
    taken
}

#[hegel::test]
fn its_peak_is_the_most_of_every_number_taken_and_its_minute_ends_with_the_last(tc: TestCase) {
    let start = Instant::now();
    let noted = noted(&tc);
    let mut history = History::default();
    for &(at, value) in &noted {
        history.note(start + Duration::from_millis(at), value);
    }
    let taken = taken(&noted);
    let peak = taken.iter().map(|&(_, value)| value).reduce(f64::max);
    assert_eq!(history.peak(), peak);
    let latest = taken.last().map_or(0, |&(at, _)| at);
    let last = history
        .minute(start + Duration::from_millis(latest))
        .last()
        .map(|(_, value)| value);
    assert_eq!(last, taken.last().map(|&(_, value)| value));
}

#[hegel::test]
fn its_minute_is_every_number_taken_within_a_minute_of_when_it_is_looked_at(tc: TestCase) {
    let start = Instant::now();
    let noted = noted(&tc);
    let mut history = History::default();
    for &(at, value) in &noted {
        history.note(start + Duration::from_millis(at), value);
    }
    let taken = taken(&noted);
    let latest = taken.last().map_or(0, |&(at, _)| at);
    let looked = latest + tc.draw(gs::integers::<u64>().max_value(120_000));
    let minute: Vec<(Duration, f64)> = history
        .minute(start + Duration::from_millis(looked))
        .collect();
    let expected: Vec<(Duration, f64)> = taken
        .iter()
        .map(|&(at, value)| (Duration::from_millis(looked - at), value))
        .filter(|&(ago, _)| ago <= MINUTE)
        .collect();
    assert_eq!(minute, expected);
    let most = taken
        .iter()
        .filter(|&&(at, _)| latest - at <= 60_000)
        .map(|&(_, value)| value)
        .reduce(f64::max);
    assert_eq!(history.most(), most);
}
