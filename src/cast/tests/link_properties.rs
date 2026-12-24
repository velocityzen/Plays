use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Any number a device may send: of any bits, not a number, infinite, or
/// past a clock's or a live stream's count, or near none.
#[hegel::composite]
fn any_number(tc: &TestCase) -> f64 {
    match tc.draw(gs::integers::<u8>().max_value(2)) {
        0 => f64::from_bits(tc.draw(gs::integers::<u64>())),
        1 => tc.draw(gs::floats::<f64>().allow_nan(true).allow_infinity(true)),
        _ => tc.draw(gs::sampled_from(vec![
            0.0,
            -0.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::MAX,
            f64::MIN_POSITIVE,
            LONGEST,
            LONGEST.next_up(),
            1.7e9,
            1e19,
        ])),
    }
}

/// Whatever numbers a Chromecast, DLNA renderer, AirPlay receiver or
/// other Plays says, where it is is taken to be from none to a hundred
/// years in, how long its media is and how far it loaded as none or as
/// long, and how fast it plays as the nearest speed Plays plays at, or its own where it's no
/// number; numbers there taken as said.
#[hegel::test]
fn any_numbers_a_device_says_are_taken_within_reason(tc: TestCase) {
    let (position, duration) = (tc.draw(any_number()), tc.draw(gs::optional(any_number())));
    let loaded = tc.draw(gs::optional(any_number()));
    let speed = tc.draw(any_number());
    let state = tc.draw(gs::sampled_from(vec![
        State::Buffering,
        State::Playing,
        State::Paused,
        State::Ended,
    ]));
    let said = Status {
        state,
        position: Seconds(position),
        at: None,
        duration: duration.map(Seconds),
        loaded: loaded.map(Seconds),
        speed,
    };
    let taken = in_reason(said);
    assert!(
        (0.0..=LONGEST).contains(&taken.position.0),
        "{position} as {}",
        taken.position.0
    );
    assert!(
        taken
            .duration
            .is_none_or(|taken| (0.0..=LONGEST).contains(&taken.0)),
        "{duration:?}"
    );
    let reasonable = |time: f64| (0.0..=LONGEST).contains(&time);
    if reasonable(position) {
        assert_eq!(taken.position.0.to_bits(), position.to_bits());
    } else {
        // Out of reason, from the start.
        assert_eq!(taken.position.0.to_bits(), 0.0_f64.to_bits(), "{position}");
    }
    let duration = duration.filter(|&time| reasonable(time));
    assert_eq!(taken.duration, duration.map(Seconds));
    let loaded = loaded.filter(|&time| reasonable(time));
    assert_eq!(taken.loaded, loaded.map(Seconds));
    assert_eq!(taken.state, state);
    let speeds = media::tempo::MIN_SPEED..=media::tempo::MAX_SPEED;
    if speeds.contains(&speed) {
        assert_eq!(taken.speed.to_bits(), speed.to_bits());
    } else if speed.is_nan() {
        assert_eq!(taken.speed, 1.0);
    } else {
        // Past them, the nearest.
        let nearest = if speed < 1.0 {
            speeds.start()
        } else {
            speeds.end()
        };
        assert_eq!(taken.speed, *nearest, "{speed}");
    }
}
