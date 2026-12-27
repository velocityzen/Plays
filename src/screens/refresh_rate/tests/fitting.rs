use super::*;

/// The modes of a screen with these `rates`, refreshing now at `now`, their
/// ids from 0.
pub(crate) fn modes(rates: &[f64], now: f64) -> Modes {
    let all: Vec<Mode> = (0..)
        .zip(rates)
        .map(|(id, &rate)| Mode { id, rate })
        .collect();
    let now = *(all.iter().find(|mode| mode.rate == now)).expect("one of the rates");
    Modes { now, all }
}

/// The rate chosen for each of the frame rates of films and TV: 23.976, 24,
/// 25, 29.97, 30, 50, 59.94 and 60, on a screen with these `rates` that is at
/// `now`.
fn chosen(rates: &[f64], now: f64) -> [f64; 8] {
    let modes = modes(rates, now);
    [
        24000.0 / 1001.0,
        24.0,
        25.0,
        30000.0 / 1001.0,
        30.0,
        50.0,
        60000.0 / 1001.0,
        60.0,
    ]
    .map(|frame_rate| choose(&modes, modes.now, frame_rate).rate)
}

/// The screen of a MacBook Pro, as Core Graphics lists it. 120 Hz fits most
/// video, so only the video of PAL countries changes it.
#[test]
fn a_macbooks_120_hz_screen_changes_for_25_and_50_frames_alone() {
    let rates = [
        120.0,
        60.0,
        59.93998718261719,
        50.0,
        48.0,
        47.94999694824219,
    ];
    assert_eq!(
        chosen(&rates, 120.0),
        [120., 120., 50., 120., 120., 50., 120., 120.]
    );
    // The same screen set to 60 Hz by its owner.
    assert_eq!(
        chosen(&rates, 60.0),
        [
            47.94999694824219,
            48.,
            50.,
            59.93998718261719,
            60.,
            50.,
            59.93998718261719,
            60.
        ]
    );
}

/// A 4K TV over HDMI 2.0: each video has a rate of its own.
#[test]
fn a_60_hz_tv_takes_the_rate_of_each_video() {
    let rates = [60.0, 59.94, 50.0, 30.0, 29.97, 25.0, 24.0, 23.976];
    assert_eq!(
        chosen(&rates, 60.0),
        [23.976, 24., 50., 59.94, 60., 50., 59.94, 60.]
    );
}

/// A TV with 120 Hz: the nearest multiple to its own rate, not the frame rate
/// itself, which moves the controls slowly.
#[test]
fn a_120_hz_tv_prefers_the_multiple_nearest_to_its_own_rate() {
    let rates = [
        120.0, 119.88, 100.0, 60.0, 59.94, 50.0, 30.0, 25.0, 24.0, 23.976,
    ];
    assert_eq!(
        chosen(&rates, 60.0),
        [119.88, 120., 50., 59.94, 60., 50., 59.94, 60.]
    );
    assert_eq!(
        chosen(&rates, 100.0),
        [119.88, 120., 100., 119.88, 120., 100., 119.88, 120.]
    );
}

/// A 165 Hz monitor for games, with the rounded rates that its modes have on
/// X11.
#[test]
fn a_165_hz_monitor_goes_down_to_what_fits() {
    let rates = [165.08, 144.0, 119.998, 99.946, 59.951];
    assert_eq!(
        chosen(&rates, 165.08),
        [
            144., 144., 99.946, 119.998, 119.998, 99.946, 119.998, 119.998
        ]
    );
}

#[test]
fn a_monitor_with_60_hz_alone_stays_as_it_is() {
    assert_eq!(chosen(&[60.0], 60.0), [60.0; 8]);
    assert_eq!(chosen(&[59.951], 59.951), [59.951; 8]);
}

/// 24 Hz is taken for 23.976 frames only where nothing shows them evenly.
#[test]
fn the_other_rate_of_a_pair_fits_if_its_own_is_missing() {
    let film = 24000.0 / 1001.0;
    let modes = modes(&[60.0, 50.0, 24.0], 60.0);
    assert_eq!(choose(&modes, modes.now, film).rate, 24.0);
    assert_eq!(fit(24.0, film), Some(Fit::Nearly));
    assert_eq!(fit(23.976, film), Some(Fit::Even));
    assert_eq!(fit(23.976, 24.0), Some(Fit::Nearly));
    assert_eq!(fit(120.0, film), Some(Fit::Even), "too fast to see");
    assert_eq!(fit(60.0, film), None);
}

/// Phones and screen recordings have rates of their own, and some files say
/// nonsense. No screen has a rate for them.
#[test]
fn a_frame_rate_that_nothing_fits_changes_nothing() {
    let rates = [60.0, 59.94, 50.0, 24.0];
    let screen = modes(&rates, 60.0);
    for odd in [
        29.87,
        17.3,
        0.0,
        -24.0,
        1e9,
        240.0,
        f64::NAN,
        f64::INFINITY,
        f64::MIN_POSITIVE,
    ] {
        assert_eq!(choose(&screen, screen.now, odd), screen.now, "{odd}");
    }
    // A screen that says no rate, as some virtual ones do.
    let silent = modes(&[0.0], 0.0);
    assert_eq!(choose(&silent, silent.now, 24.0), silent.now);
}

/// At 50 Hz for a file with 25 frames, a file with 50 leaves the screen as it
/// is, and one with 24 gives it its own rate back.
#[test]
fn the_next_file_changes_the_screen_only_if_its_rate_does_not_fit() {
    let mut modes = modes(&[120.0, 60.0, 50.0, 48.0], 120.0);
    let own = modes.now;
    modes.now = choose(&modes, own, 25.0);
    assert_eq!(modes.now.rate, 50.0);
    assert_eq!(choose(&modes, own, 50.0).rate, 50.0);
    assert_eq!(choose(&modes, own, 24.0), own);
    assert_eq!(choose(&modes, own, 17.3), own, "nothing fits");
}
