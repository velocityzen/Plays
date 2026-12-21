use std::time::{Duration, Instant};

use super::*;

/// Three versions, as a stream server lists them.
const BITRATES: [f64; 3] = [1e6, 2.5e6, 6e6];
/// What BOLA, as dash.js reckons it, keeps ahead at most and wants at
/// least for each of them, in seconds.
const MOST_AHEAD: [f64; 3] = [14.465, 18.556, 22.465];
const LEAST_AHEAD: [f64; 3] = [0.0, 11.737, 15.764];

fn near(value: f64, expected: f64) -> bool {
    (value - expected).abs() < 0.001
}

fn segment(version: usize, number: u64) -> Segment {
    Segment {
        version,
        number,
        duration: 2.0,
    }
}

/// BOLA at `version`, past its start, with `placeholder` seconds counted
/// as ahead.
fn steady(version: usize, placeholder: f64) -> Bola {
    let mut bola = Bola::new(&BITRATES, version);
    bola.state = State::Steady;
    bola.placeholder = placeholder;
    bola
}

#[test]
fn it_picks_heavier_as_more_is_ahead() {
    let parameters = Parameters::new(&BITRATES).unwrap();
    for (ahead, version) in [
        (0.0, 0),
        (7.2, 0),
        (7.3, 1),
        (11.2, 1),
        (11.3, 2),
        (30.0, 2),
    ] {
        assert_eq!(parameters.by_ahead(ahead), version, "{ahead} s ahead");
    }
}

#[test]
fn what_it_keeps_ahead_is_as_dash_js_reckons_it() {
    let parameters = Parameters::new(&BITRATES).unwrap();
    for version in 0..3 {
        let (most, least) = (
            parameters.most_ahead(version),
            parameters.least_ahead(version),
        );
        assert!(near(most, MOST_AHEAD[version]), "{version}: {most}");
        assert!(near(least, LEAST_AHEAD[version]), "{version}: {least}");
    }
}

#[test]
fn one_version_or_versions_all_alike_never_pick() {
    let now = Instant::now();
    for bitrates in [&[1e6][..], &[2e6, 2e6]] {
        let mut bola = Bola::new(bitrates, 0);
        bola.fetched(segment(0, 0), now, now, 0.0);
        bola.ran_out();
        bola.seeked();
        bola.dropped(0, 0.0);
        assert_eq!(bola.pick(now, 30.0, Some(1e9)), None, "{bitrates:?}");
        assert_eq!(bola.placeholder, 0.0);
    }
}

/// As it starts, it picks by the throughput, and counts what that version
/// wants ahead as ahead.
#[test]
fn it_starts_by_the_throughput() {
    let now = Instant::now();
    let mut bola = Bola::new(&BITRATES, 0);
    assert_eq!(bola.pick(now, 3.0, None), None, "no throughput yet");
    assert_eq!(bola.pick(now, 3.0, Some(3e6)), Some((1, Duration::ZERO)));
    assert!(
        near(bola.placeholder, LEAST_AHEAD[1] - 3.0),
        "{}",
        bola.placeholder
    );
    assert_eq!(bola.state, State::Startup, "no segment yet");
}

/// Once a segment's time is ahead, it picks by what is ahead, the
/// placeholder with it.
#[test]
fn once_a_segment_is_ahead_it_picks_by_what_is_ahead() {
    let now = Instant::now();
    let mut bola = Bola::new(&BITRATES, 0);
    bola.fetched(segment(0, 0), now, now, 0.0);
    assert_eq!(bola.pick(now, 1.9, Some(20e6)), Some((2, Duration::ZERO)));
    assert_eq!(bola.state, State::Startup, "less than a segment ahead");
    assert_eq!(bola.pick(now, 2.0, Some(20e6)), Some((2, Duration::ZERO)));
    assert_eq!(bola.state, State::Steady, "a segment ahead");
    assert!(
        near(bola.placeholder, LEAST_AHEAD[2] - 2.0),
        "{}",
        bola.placeholder
    );
    // It no longer needs a throughput.
    assert_eq!(bola.pick(now, 2.0, None), Some((2, Duration::ZERO)));
}

#[test]
fn it_moves_up_no_further_than_the_throughput_keeps_up_with() {
    let now = Instant::now();
    let mut bola = steady(0, 0.0);
    assert_eq!(bola.pick(now, 12.0, Some(3e6)).unwrap().0, 1);
    let mut bola = steady(0, 0.0);
    assert_eq!(bola.pick(now, 12.0, Some(1.2e6)).unwrap().0, 0);
    // It doesn't move down for it.
    let mut bola = steady(1, 0.0);
    assert_eq!(bola.pick(now, 12.0, Some(1.2e6)).unwrap().0, 1);
    let mut bola = steady(2, 0.0);
    assert_eq!(bola.pick(now, 12.0, None).unwrap().0, 2);
}

/// Past what it keeps at a version, it waits, unless at the heaviest.
#[test]
fn it_waits_rather_than_fill_up_on_a_light_version() {
    let now = Instant::now();
    let (version, wait) = steady(0, 0.0).pick(now, 20.0, Some(1.2e6)).unwrap();
    assert_eq!(version, 0);
    assert!(near(wait.as_secs_f64(), 20.0 - MOST_AHEAD[0]), "{wait:?}");
    let (version, wait) = steady(2, 0.0).pick(now, 30.0, Some(20e6)).unwrap();
    assert_eq!((version, wait), (2, Duration::ZERO), "the heaviest");
}

/// What it would wait comes out of the placeholder first.
#[test]
fn the_placeholder_waits_first() {
    let now = Instant::now();
    let mut bola = steady(0, 10.0);
    let (version, wait) = bola.pick(now, 10.0, Some(1.2e6)).unwrap();
    assert_eq!((version, wait), (0, Duration::ZERO));
    assert!(
        near(bola.placeholder, MOST_AHEAD[0] - 10.0),
        "{}",
        bola.placeholder
    );
    let mut bola = steady(0, 2.0);
    let (_, wait) = bola.pick(now, 20.0, Some(1.2e6)).unwrap();
    assert!(near(wait.as_secs_f64(), 20.0 - MOST_AHEAD[0]), "{wait:?}");
    assert_eq!(bola.placeholder, 0.0);
}

/// The time since the last segment came, and then since the last pick,
/// counts as ahead.
#[test]
fn the_time_it_waited_counts_as_ahead() {
    let now = Instant::now();
    let mut bola = steady(0, 0.0);
    bola.fetched(segment(0, 0), now, now, 0.0);
    let later = now + Duration::from_secs(8);
    assert_eq!(bola.pick(later, 0.0, Some(20e6)).unwrap().0, 1);
    assert!(near(bola.placeholder, 8.0), "{}", bola.placeholder);
    let then = later + Duration::from_secs(2);
    bola.pick(then, 0.0, Some(20e6));
    assert!(near(bola.placeholder, 10.0), "{}", bola.placeholder);
    let mut fresh = steady(0, 0.0);
    fresh.fetched(segment(0, 0), now, now, 0.0);
    assert_eq!(fresh.pick(now, 0.0, Some(20e6)).unwrap().0, 0, "no time");
}

#[test]
fn what_ran_out_counts_none_ahead() {
    let now = Instant::now();
    let mut bola = steady(1, 5.0);
    bola.pick(now, 0.0, Some(3e6));
    bola.ran_out();
    assert_eq!(bola.placeholder, 0.0);
    assert_eq!((bola.last_pick, bola.last_came), (None, None));
    let mut starting = Bola::new(&BITRATES, 0);
    starting.pick(now, 0.0, Some(3e6));
    let placeholder = starting.placeholder;
    starting.ran_out();
    assert_eq!(starting.placeholder, placeholder, "as it starts");
}

/// A segment fetched again added nothing ahead: its time counts as ahead.
#[test]
fn a_segment_fetched_again_adds_its_time() {
    let now = Instant::now();
    let mut bola = steady(0, 0.0);
    bola.fetched(segment(0, 5), now, now, 0.0);
    assert_eq!(bola.placeholder, 0.0);
    bola.fetched(segment(0, 5), now, now, 0.0);
    assert_eq!(bola.placeholder, 2.0);
    bola.fetched(segment(0, 6), now, now, 0.0);
    assert!(near(bola.placeholder, 2.0 * DECAY), "{}", bola.placeholder);
    assert_eq!(bola.furthest, Some(6));
}

/// After each segment, the placeholder is no more than lets the version
/// fetched be picked as it was asked for.
#[test]
fn the_placeholder_is_cut_to_the_version_fetched() {
    let now = Instant::now();
    let mut bola = steady(2, 20.0);
    bola.fetched(segment(0, 0), now, now + Duration::from_secs(1), 5.0);
    assert_eq!(bola.version, 0);
    assert!(
        near(bola.placeholder, MOST_AHEAD[0] - 6.0),
        "{}",
        bola.placeholder
    );
    // Under the cut, it decays by 1% a segment.
    let mut bola = steady(2, 1.0);
    bola.fetched(segment(2, 0), now, now, 5.0);
    assert!(near(bola.placeholder, 0.99), "{}", bola.placeholder);
}

#[test]
fn a_seek_starts_it_again_by_the_throughput() {
    let now = Instant::now();
    let mut bola = steady(2, 5.0);
    bola.fetched(segment(2, 9), now, now, 20.0);
    bola.seeked();
    assert_eq!(bola.state, State::Startup);
    assert_eq!(bola.placeholder, 0.0);
    assert_eq!((bola.furthest, bola.last_duration), (None, None));
    assert_eq!(bola.last_came, None);
    assert_eq!(bola.pick(now, 0.0, Some(1.2e6)), Some((0, Duration::ZERO)));
}

#[test]
fn a_dropped_fetch_cuts_the_placeholder() {
    let mut bola = steady(2, 20.0);
    bola.dropped(1, 5.0);
    assert_eq!(bola.version, 1);
    assert!(
        near(bola.placeholder, LEAST_AHEAD[1] - 5.0),
        "{}",
        bola.placeholder
    );
    bola.dropped(0, 5.0);
    assert!(near(bola.placeholder, 5.0), "{}", bola.placeholder);
    bola.dropped(0, 20.0);
    assert_eq!(bola.placeholder, 0.0);
}
