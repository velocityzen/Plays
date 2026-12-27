use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Up to twelve modes, from 1 to 500 Hz or a rate that screens really have,
/// one of them in use, and one of them the screen's own.
fn screen(tc: &TestCase) -> (Modes, Mode) {
    let real = [23.976, 24.0, 25.0, 47.952, 48.0, 50.0, 59.94, 60.0, 120.0];
    let count = tc.draw(gs::integers::<u64>().min_value(1).max_value(12));
    let all: Vec<Mode> = (0..count)
        .map(|id| {
            let rate = if tc.draw(gs::booleans()) {
                tc.draw(gs::sampled_from(real.to_vec()))
            } else {
                tc.draw(gs::floats::<f64>().min_value(1.0).max_value(500.0))
            };
            Mode { id, rate }
        })
        .collect();
    let now = tc.draw(gs::sampled_from(all.clone()));
    let own = tc.draw(gs::sampled_from(all.clone()));
    (Modes { now, all }, own)
}

fn frame_rate(tc: &TestCase) -> f64 {
    let real = [24000.0 / 1001.0, 24.0, 25.0, 30.0, 50.0, 60.0];
    if tc.draw(gs::booleans()) {
        tc.draw(gs::sampled_from(real.to_vec()))
    } else {
        tc.draw(gs::floats::<f64>().min_value(0.5).max_value(300.0))
    }
}

/// How good a mode is for a video: 0 for even, 1 for nearly, 2 for neither.
fn grade(mode: Mode, frame_rate: f64) -> u8 {
    match fit(mode.rate, frame_rate) {
        Some(Fit::Even) => 0,
        Some(Fit::Nearly) => 1,
        None => 2,
    }
}

/// Whatever the screen and the video are, the mode chosen is one of the
/// screen's, none of them fits better, and one that doesn't fit is its own.
#[hegel::test(test_cases = 500)]
fn no_mode_fits_better_than_the_one_chosen(tc: TestCase) {
    let (modes, own) = screen(&tc);
    let frame_rate = frame_rate(&tc);
    let chosen = choose(&modes, own, frame_rate);
    assert!(modes.all.contains(&chosen));
    let best = (modes.all.iter().map(|&mode| grade(mode, frame_rate))).min();
    assert_eq!(Some(grade(chosen, frame_rate)), best);
    if best == Some(2) {
        assert_eq!(chosen, own);
    }
}

/// Once at the rate for a video, a screen stays there for the next video at
/// the same rate, so the screen never goes black twice.
#[hegel::test(test_cases = 500)]
fn choosing_again_changes_nothing(tc: TestCase) {
    let (mut modes, own) = screen(&tc);
    let frame_rate = frame_rate(&tc);
    modes.now = choose(&modes, own, frame_rate);
    assert_eq!(choose(&modes, own, frame_rate), modes.now);
}
