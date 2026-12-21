use std::time::{Duration, Instant};

use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Three versions, as a stream server lists them.
const BITRATES: [u64; 3] = [1_000_000, 2_500_000, 6_000_000];
/// How long each segment plays, in seconds.
const SEGMENT: f64 = 2.0;
/// How big a piece of a fetch is.
const PIECE: u64 = 16 * 1024;

/// A throughput measured steady at `megabits` a second.
fn measured(megabits: f64) -> Throughput {
    let mut throughput = Throughput::default();
    throughput.add(Sample {
        rate: megabits * 1e6,
        took: Duration::from_secs(2),
    });
    throughput
}

fn ahead(seconds: f64) -> Buffer {
    Buffer {
        ahead: seconds,
        ended: false,
    }
}

fn segment(version: usize, number: u64) -> Segment {
    Segment {
        version,
        number,
        duration: SEGMENT,
    }
}

/// `count` segments fetched at `now`, with nothing ahead.
fn fetch_segments(abr: &mut Abr, now: Instant, count: u64) {
    for number in 0..count {
        let fetch = Fetch::new(now, None);
        abr.fetched(now, segment(abr.version(), number), &fetch, ahead(0.0));
    }
}

/// A fetch of `size` bytes asked for at `asked`, of which `pieces` came,
/// the first 100 ms on, then each as fast as `megabits` a second
/// brings it.
fn coming(asked: Instant, size: Option<u64>, pieces: u64, megabits: f64) -> Fetch {
    let mut fetch = Fetch::new(asked, size);
    let every = Duration::from_secs_f64(PIECE as f64 * 8.0 / (megabits * 1e6));
    let first = asked + Duration::from_millis(100);
    for piece in 0..pieces {
        fetch.piece(first + every * piece as u32, PIECE);
    }
    fetch
}

/// When the last piece of a fetch `coming` gives came.
fn last_piece(asked: Instant, pieces: u64, megabits: f64) -> Instant {
    let every = Duration::from_secs_f64(PIECE as f64 * 8.0 / (megabits * 1e6));
    asked + Duration::from_millis(100) + every * (pieces as u32 - 1)
}

#[test]
fn it_takes_versions_lightest_first_and_nothing_else() {
    assert!(Abr::new(&[]).is_none(), "no versions");
    assert!(Abr::new(&[0, 1_000]).is_none(), "a bitrate of none");
    assert!(Abr::new(&[2_000, 1_000]).is_none(), "out of order");
    assert!(Abr::new(&[1_000, 1_000]).is_some(), "two alike");
}

#[test]
fn it_starts_at_the_heaviest_version_within_1_mbit() {
    let version = |bitrates: &[u64]| Abr::new(bitrates).unwrap().version();
    assert_eq!(version(&BITRATES), 0);
    assert_eq!(version(&[500_000, 1_000_000, 2_000_000]), 1);
    assert_eq!(version(&[2_000_000, 5_000_000]), 0, "none within");
}

#[test]
fn it_starts_at_a_version_it_is_told() {
    let abr = Abr::starting_at(&BITRATES, 2).unwrap();
    assert_eq!(abr.version(), 2);
    let mut abr = Abr::starting_at(&BITRATES, 1).unwrap();
    let pick = abr.pick(Instant::now(), ahead(5.0), SEGMENT, &Throughput::default());
    assert_eq!(pick.version, 1, "nothing measured, it stays there");
    let pick = abr.pick(Instant::now(), ahead(5.0), SEGMENT, &measured(1.5));
    assert_eq!(pick.version, 0, "and moves from there");
}

#[test]
fn it_starts_at_no_version_it_does_not_have() {
    assert!(Abr::starting_at(&BITRATES, 3).is_none());
    assert!(Abr::starting_at(&[], 0).is_none());
    assert!(Abr::starting_at(&[2_000, 1_000], 0).is_none());
}

#[test]
fn with_nothing_measured_the_version_stays() {
    let mut abr = Abr::new(&BITRATES).unwrap();
    let pick = abr.pick(Instant::now(), ahead(5.0), SEGMENT, &Throughput::default());
    assert_eq!(
        pick,
        Pick {
            version: 0,
            wait: Duration::ZERO,
            by: None
        }
    );
}

#[test]
fn the_throughput_rule_picks_the_heaviest_within_90_percent() {
    let now = Instant::now();
    let mut abr = Abr::new(&BITRATES).unwrap();
    for (megabits, version) in [(3.0, 1), (2.7, 0), (20.0, 2), (6.0, 1)] {
        let pick = abr.pick(now, ahead(5.0), SEGMENT, &measured(megabits));
        assert_eq!(pick.version, version, "{megabits} Mbit/s");
        assert_eq!(pick.by, Some(Rule::Throughput));
        assert_eq!(abr.version(), version);
    }
}

#[test]
fn the_throughput_rule_says_nothing_once_what_is_ahead_ran_out() {
    let mut abr = Abr::new(&BITRATES).unwrap();
    let pick = abr.pick(Instant::now(), ahead(0.2), SEGMENT, &measured(20.0));
    assert_eq!((pick.version, pick.by), (0, None));
    let ended = Buffer {
        ahead: 0.0,
        ended: true,
    };
    let pick = abr.pick(Instant::now(), ended, SEGMENT, &measured(20.0));
    assert_eq!((pick.version, pick.by), (2, Some(Rule::Throughput)));
}

#[test]
fn bola_takes_over_from_12_s_ahead_and_gives_back_below_6() {
    let now = Instant::now();
    let mut abr = Abr::new(&BITRATES).unwrap();
    let throughput = measured(20.0);
    for (seconds, rule) in [
        (11.9, Rule::Throughput),
        (12.0, Rule::Bola),
        (6.0, Rule::Bola),
        (5.9, Rule::Throughput),
        (11.9, Rule::Throughput),
    ] {
        let pick = abr.pick(now, ahead(seconds), SEGMENT, &throughput);
        assert_eq!(pick.by, Some(rule), "{seconds} s ahead");
    }
}

/// Once BOLA picks by what is ahead, it waits rather than fill up on a
/// light version.
#[test]
fn bola_says_to_wait_with_much_ahead_of_a_light_version() {
    let now = Instant::now();
    let mut abr = Abr::new(&BITRATES).unwrap();
    let throughput = measured(1.2);
    assert_eq!(
        abr.pick(now, ahead(13.0), SEGMENT, &throughput).by,
        Some(Rule::Bola)
    );
    fetch_segments(&mut abr, now, 1);
    let pick = abr.pick(now, ahead(20.0), SEGMENT, &throughput);
    assert_eq!(pick.wait, Duration::ZERO, "it starts by the throughput");
    let pick = abr.pick(now, ahead(20.0), SEGMENT, &throughput);
    assert_eq!((pick.version, pick.by), (0, Some(Rule::Bola)));
    let wait = pick.wait.as_secs_f64();
    assert!((wait - (20.0 - 14.465)).abs() < 0.001, "{wait} s");
}

/// It caps the bitrate at what can come before what is ahead runs out,
/// and picks the lightest once it ran out.
#[test]
fn the_insufficient_buffer_rule_caps_at_what_can_come_in_time() {
    let now = Instant::now();
    let mut abr = Abr::new(&[500_000, 1_000_000, 2_500_000, 6_000_000]).unwrap();
    let throughput = measured(2.0);
    fetch_segments(&mut abr, now, 2);
    let pick = abr.pick(now, ahead(1.0), SEGMENT, &throughput);
    assert_eq!((pick.version, pick.by), (0, Some(Rule::InsufficientBuffer)));
    let pick = abr.pick(now, ahead(4.0), SEGMENT, &throughput);
    assert_eq!((pick.version, pick.by), (1, Some(Rule::Throughput)));
    // Of two as light, the first rule's.
    let pick = abr.pick(now, ahead(2.6), SEGMENT, &throughput);
    assert_eq!((pick.version, pick.by), (1, Some(Rule::Throughput)));
    let pick = abr.pick(now, ahead(0.1), SEGMENT, &throughput);
    assert_eq!((pick.version, pick.by), (0, Some(Rule::InsufficientBuffer)));
}

#[test]
fn the_insufficient_buffer_rule_says_nothing_with_nothing_to_go_by() {
    let now = Instant::now();
    let mut abr = Abr::new(&[500_000, 1_000_000, 2_500_000, 6_000_000]).unwrap();
    let throughput = measured(2.0);
    fetch_segments(&mut abr, now, 1);
    let pick = abr.pick(now, ahead(1.0), SEGMENT, &throughput);
    assert_eq!(pick.by, Some(Rule::Throughput), "one segment in");
    fetch_segments(&mut abr, now, 1);
    let pick = abr.pick(now, ahead(0.1), 0.0, &throughput);
    assert_eq!(pick.by, None, "segments of no time");
    let pick = abr.pick(now, ahead(0.1), f64::NAN, &throughput);
    assert_eq!(pick.by, None, "segments of no time known");
    let ended = Buffer {
        ahead: 0.0,
        ended: true,
    };
    let pick = abr.pick(now, ended, SEGMENT, &throughput);
    assert_eq!(pick.by, Some(Rule::Throughput), "fetched to the end");
    abr.seeked();
    let pick = abr.pick(now, ahead(1.0), SEGMENT, &throughput);
    assert_eq!(pick.by, Some(Rule::Throughput), "after a seek");
}

#[test]
fn a_segment_of_a_version_it_has_not_is_left_out() {
    let now = Instant::now();
    let mut abr = Abr::new(&[500_000, 1_000_000, 2_500_000, 6_000_000]).unwrap();
    let fetch = coming(now, Some(1_500_000), 20, 1.0);
    for number in 0..2 {
        abr.fetched(now, segment(9, number), &fetch, ahead(1.0));
    }
    let pick = abr.pick(now, ahead(1.0), SEGMENT, &measured(2.0));
    assert_eq!(pick.by, Some(Rule::Throughput), "still settling");
    let later = last_piece(now, 20, 1.0);
    assert_eq!(abr.abandon(later, segment(9, 3), &fetch, ahead(1.0)), None);
}

/// One pick down in the last 8 keeps it below the version it left.
#[test]
fn the_switch_history_keeps_it_below_a_version_left_too_often() {
    let now = Instant::now();
    let mut abr = Abr::new(&BITRATES).unwrap();
    let (fast, slow) = (measured(20.0), measured(3.0));
    for _ in 0..7 {
        assert_eq!(abr.pick(now, ahead(5.0), SEGMENT, &fast).version, 2);
    }
    let pick = abr.pick(now, ahead(5.0), SEGMENT, &slow);
    assert_eq!((pick.version, pick.by), (1, Some(Rule::Throughput)));
    let pick = abr.pick(now, ahead(5.0), SEGMENT, &fast);
    assert_eq!((pick.version, pick.by), (1, Some(Rule::SwitchHistory)));
    // A dropped fetch clears it.
    let fetch = coming(now, Some(1_500_000), 7, 0.5);
    let at = last_piece(now, 7, 0.5);
    assert_eq!(abr.abandon(at, segment(1, 3), &fetch, ahead(5.0)), Some(0));
    let pick = abr.pick(at + HOLD, ahead(5.0), SEGMENT, &fast);
    assert_eq!((pick.version, pick.by), (2, Some(Rule::Throughput)));
}

/// A segment of 6 Mbit/s coming at 1.5 Mbit/s takes 8 s for its 2: it's
/// dropped for the 1 Mbit/s version, and it moves up again only 10 s on.
#[test]
fn a_slow_segment_is_dropped_for_the_version_its_speed_keeps_up_with() {
    let now = Instant::now();
    let mut abr = Abr::new(&BITRATES).unwrap();
    abr.pick(now, ahead(5.0), SEGMENT, &measured(20.0));
    assert_eq!(abr.version(), 2);
    let size = Some(1_500_000);
    let early = coming(now, size, 6, 1.5);
    let at = last_piece(now, 6, 1.5);
    assert_eq!(abr.abandon(at, segment(2, 7), &early, ahead(10.0)), None);
    let fetch = coming(now, size, 7, 1.5);
    let at = last_piece(now, 7, 1.5);
    assert_eq!(abr.abandon(at, segment(2, 7), &fetch, ahead(10.0)), Some(0));
    assert_eq!(abr.version(), 0);
    let pick = abr.pick(at, ahead(10.0), SEGMENT, &measured(20.0));
    assert_eq!((pick.version, pick.by), (0, None), "held");
    let pick = abr.pick(at + HOLD, ahead(10.0), SEGMENT, &measured(20.0));
    assert_eq!((pick.version, pick.by), (2, Some(Rule::Throughput)));
    let again = coming(at, size, 20, 1.0);
    let later = last_piece(at, 20, 1.0);
    assert_eq!(
        abr.abandon(later, segment(2, 7), &again, ahead(10.0)),
        None,
        "a segment is dropped once"
    );
}

/// BOLA goes on from the version another rule picked, or a drop did: it
/// moves up from there no further than the throughput keeps up with.
#[test]
fn bola_goes_on_from_the_version_picked_without_it() {
    let now = Instant::now();
    let (fast, slow) = (measured(20.0), measured(1.2));
    let steady_at_heaviest = || {
        let mut abr = Abr::new(&BITRATES).unwrap();
        assert_eq!(abr.pick(now, ahead(13.0), SEGMENT, &fast).version, 2);
        fetch_segments(&mut abr, now, 2);
        assert_eq!(
            abr.pick(now, ahead(13.0), SEGMENT, &fast).by,
            Some(Rule::Bola)
        );
        abr
    };
    let mut abr = steady_at_heaviest();
    let pick = abr.pick(now, ahead(0.1), SEGMENT, &slow);
    assert_eq!((pick.version, pick.by), (0, Some(Rule::InsufficientBuffer)));
    let pick = abr.pick(now, ahead(13.0), SEGMENT, &slow);
    assert_eq!((pick.version, pick.by), (0, Some(Rule::Bola)));
    let mut abr = steady_at_heaviest();
    let fetch = coming(now, Some(1_500_000), 7, 1.5);
    let at = last_piece(now, 7, 1.5);
    assert_eq!(abr.abandon(at, segment(2, 5), &fetch, ahead(10.0)), Some(0));
    let pick = abr.pick(at, ahead(13.0), SEGMENT, &slow);
    assert_eq!((pick.version, pick.by), (0, Some(Rule::Bola)));
}

/// After a seek, BOLA starts again by the throughput, whatever is ahead.
#[test]
fn after_a_seek_bola_starts_again_by_the_throughput() {
    let now = Instant::now();
    let mut abr = Abr::new(&BITRATES).unwrap();
    abr.pick(now, ahead(13.0), SEGMENT, &measured(20.0));
    fetch_segments(&mut abr, now, 2);
    let pick = abr.pick(now, ahead(13.0), SEGMENT, &measured(20.0));
    assert_eq!((pick.version, pick.by), (2, Some(Rule::Bola)));
    abr.seeked();
    let pick = abr.pick(now, ahead(13.0), SEGMENT, &measured(1.2));
    assert_eq!((pick.version, pick.by), (0, Some(Rule::Bola)));
}

/// Once what was ahead ran out, BOLA counts no time before then as time
/// it waited, and picks by what is ahead alone again.
#[test]
fn once_what_was_ahead_ran_out_bola_counts_none_waited() {
    let now = Instant::now();
    let throughput = measured(3.0);
    let mut abr = Abr::new(&BITRATES).unwrap();
    abr.pick(now, ahead(13.0), SEGMENT, &throughput);
    fetch_segments(&mut abr, now, 2);
    let pick = abr.pick(now, ahead(13.0), SEGMENT, &throughput);
    assert_eq!((pick.version, pick.by), (1, Some(Rule::Bola)));
    let pick = abr.pick(now, ahead(0.1), SEGMENT, &throughput);
    assert_eq!((pick.version, pick.by), (0, Some(Rule::InsufficientBuffer)));
    let later = now + Duration::from_secs(60);
    let pick = abr.pick(later, ahead(12.5), SEGMENT, &throughput);
    assert_eq!((pick.version, pick.by), (1, Some(Rule::Bola)));
    let pick = abr.pick(later, ahead(7.0), SEGMENT, &throughput);
    assert_eq!((pick.version, pick.by), (0, Some(Rule::Bola)));
}

/// It moves down while held, but not up.
#[test]
fn held_it_still_moves_down() {
    let now = Instant::now();
    let mut abr = Abr::new(&[500_000, 1_000_000, 2_500_000, 6_000_000]).unwrap();
    abr.pick(now, ahead(5.0), SEGMENT, &measured(20.0));
    fetch_segments(&mut abr, now, 2);
    let fetch = coming(now, Some(1_500_000), 7, 1.5);
    let at = last_piece(now, 7, 1.5);
    assert_eq!(abr.abandon(at, segment(3, 2), &fetch, ahead(10.0)), Some(1));
    // The throughput rule says nothing, and what is ahead cannot move it
    // up: no rule picks.
    let pick = abr.pick(at, ahead(10.0), SEGMENT, &measured(1.0));
    assert_eq!((pick.version, pick.by), (1, None));
    let pick = abr.pick(at, ahead(0.1), SEGMENT, &measured(20.0));
    assert_eq!((pick.version, pick.by), (0, Some(Rule::InsufficientBuffer)));
}

#[test]
fn a_segment_is_not_dropped_unless_it_would_run_out_what_is_ahead() {
    let now = Instant::now();
    let size = Some(1_500_000);
    let slow = coming(now, size, 7, 1.5);
    let at = last_piece(now, 7, 1.5);
    let cases = [
        ("more than 18 s ahead", 18.1, size, 7, 1.5, segment(2, 0)),
        ("too few pieces", 10.0, size, 5, 0.3, segment(2, 0)),
        ("too soon", 10.0, size, 7, 100.0, segment(2, 0)),
        ("no size", 10.0, None, 7, 1.5, segment(2, 0)),
        ("the lightest", 10.0, size, 7, 0.5, segment(0, 0)),
        ("fast enough", 10.0, size, 20, 4.0, segment(2, 0)),
        (
            "all but what a lighter one is",
            10.0,
            size,
            77,
            1.5,
            segment(2, 0),
        ),
        (
            "no more left than a lighter one's whole",
            10.0,
            Some(196_608),
            10,
            0.4,
            segment(2, 0),
        ),
        ("all of it", 10.0, Some(7 * PIECE), 7, 0.2, segment(2, 0)),
        (
            "more than it said",
            10.0,
            Some(6 * PIECE),
            7,
            0.2,
            segment(2, 0),
        ),
        ("a version it hasn't", 10.0, size, 7, 1.5, segment(3, 0)),
    ];
    for (why, seconds, size, pieces, megabits, segment) in cases {
        let mut abr = Abr::new(&BITRATES).unwrap();
        let fetch = coming(now, size, pieces, megabits);
        let at = last_piece(now, pieces, megabits);
        assert_eq!(
            abr.abandon(at, segment, &fetch, ahead(seconds)),
            None,
            "{why}"
        );
    }
    let mut abr = Abr::new(&BITRATES).unwrap();
    assert_eq!(
        abr.abandon(at, segment(2, 0), &slow, ahead(18.0)),
        Some(0),
        "18 s ahead"
    );
    let mut abr = Abr::new(&BITRATES).unwrap();
    let most = coming(now, size, 76, 1.5);
    let at = last_piece(now, 76, 1.5);
    assert_eq!(
        abr.abandon(at, segment(2, 0), &most, ahead(10.0)),
        Some(0),
        "76 pieces"
    );
}

/// What happens to it, of the stream's versions.
#[derive(Debug)]
enum Event {
    Pick {
        ahead: f64,
        ended: bool,
        duration: f64,
        megabits: Option<f64>,
    },
    Fetched {
        version: usize,
        number: u64,
        ahead: f64,
    },
    Abandon {
        version: usize,
        number: u64,
        pieces: u64,
        megabits: f64,
        ahead: f64,
    },
    Seek,
    Wait(f64),
}

#[hegel::composite]
fn event(tc: &TestCase) -> Event {
    let seconds = || gs::floats::<f64>().min_value(0.0).max_value(60.0);
    let megabits = || gs::floats::<f64>().min_value(0.0).max_value(100.0);
    match tc.draw(gs::integers::<u8>().max_value(4)) {
        0 => Event::Pick {
            ahead: tc.draw(seconds()),
            ended: tc.draw(gs::booleans()),
            duration: tc.draw(gs::floats::<f64>().min_value(0.0).max_value(10.0)),
            megabits: tc.draw(gs::booleans()).then(|| tc.draw(megabits())),
        },
        1 => Event::Fetched {
            version: tc.draw(gs::integers::<usize>().max_value(7)),
            number: tc.draw(gs::integers::<u64>().max_value(20)),
            ahead: tc.draw(seconds()),
        },
        2 => Event::Abandon {
            version: tc.draw(gs::integers::<usize>().max_value(7)),
            number: tc.draw(gs::integers::<u64>().max_value(20)),
            pieces: tc.draw(gs::integers::<u64>().min_value(1).max_value(90)),
            megabits: tc.draw(gs::floats::<f64>().min_value(0.1).max_value(100.0)),
            ahead: tc.draw(seconds()),
        },
        3 => Event::Seek,
        _ => Event::Wait(tc.draw(seconds())),
    }
}

/// Whatever it's told, it picks one of the versions, and says to wait a
/// while of no more than a minute.
#[hegel::test]
fn it_picks_one_of_the_versions_whatever_it_is_told(tc: TestCase) {
    let mut bitrates = tc.draw(
        gs::vecs(gs::integers::<u64>().min_value(1).max_value(50_000_000))
            .min_size(1)
            .max_size(6),
    );
    bitrates.sort_unstable();
    let mut abr = Abr::new(&bitrates).unwrap();
    let mut now = Instant::now();
    for event in tc.draw(gs::vecs(event()).max_size(40)) {
        match event {
            Event::Pick {
                ahead,
                ended,
                duration,
                megabits,
            } => {
                let throughput = megabits.map_or_else(Throughput::default, measured);
                let pick = abr.pick(now, Buffer { ahead, ended }, duration, &throughput);
                assert!(pick.version < bitrates.len(), "{pick:?}");
                assert_eq!(pick.version, abr.version());
                assert!(pick.wait <= Duration::from_secs(60), "{pick:?}");
            }
            Event::Fetched {
                version,
                number,
                ahead,
            } => {
                let fetch = coming(now, Some(1_000_000), 10, 5.0);
                abr.fetched(now, segment(version, number), &fetch, self::ahead(ahead));
            }
            Event::Abandon {
                version,
                number,
                pieces,
                megabits,
                ahead,
            } => {
                let fetch = coming(now, Some(1_500_000), pieces, megabits);
                let at = last_piece(now, pieces, megabits);
                let to = abr.abandon(at, segment(version, number), &fetch, self::ahead(ahead));
                if let Some(to) = to {
                    assert!(to < version, "{to} from {version}");
                    assert_eq!(to, abr.version());
                }
            }
            Event::Seek => abr.seeked(),
            Event::Wait(seconds) => now += Duration::from_secs_f64(seconds),
        }
        assert!(abr.version() < bitrates.len());
    }
}
