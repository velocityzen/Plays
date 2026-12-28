use hegel::TestCase;
use hegel::generators as gs;

use super::*;

const RATE: u32 = 48_000;

/// Bands with only the one at `index` changed.
fn only(index: usize, gain: f32) -> Bands {
    Bands::default().with_gain(index, gain)
}

/// How much louder `bands` make a tone of `hertz` at `rate`, in decibels.
fn louder(bands: Bands, hertz: f32, rate: u32) -> f64 {
    let mut filters = Filters::new(rate);
    filters.go_to(bands, true);
    let frames = rate as usize * 2;
    let (mut before, mut after) = (0.0, 0.0);
    for i in 0..frames {
        let turns = f64::from(hertz) * i as f64 / f64::from(rate);
        let sample = (turns * std::f64::consts::TAU).sin() as f32 * 0.1;
        let [left, right] = filters.next([sample, -sample]);
        assert_eq!(left, -right, "both channels alike");
        // Once the filters have settled.
        if i > frames / 2 {
            before += f64::from(sample).powi(2);
            after += f64::from(left).powi(2);
        }
    }
    10.0 * (after / before).log10()
}

#[test]
fn each_band_changes_its_own_frequency_by_its_gain() {
    for (index, hertz) in BAND_FREQUENCIES.into_iter().enumerate() {
        for gain in [-12.0, -3.0, 0.5, 6.0, 12.0] {
            let louder = louder(only(index, gain), hertz, RATE);
            assert!(
                (louder - f64::from(gain)).abs() < 0.05,
                "{louder} dB at {hertz} Hz for {gain}"
            );
        }
    }
}

#[test]
fn a_band_leaves_what_is_far_from_it() {
    let at_1000 = only(5, 12.0);
    for (hertz, most) in [(500.0, 3.0), (2_000.0, 3.0), (125.0, 0.3), (8_000.0, 0.3)] {
        let louder = louder(at_1000, hertz, RATE);
        assert!((0.0..most).contains(&louder), "{louder} dB at {hertz} Hz");
    }
}

/// A rate has no sound at half of it and above, so nor has it a band there.
#[test]
fn a_band_above_what_the_rate_has_does_nothing() {
    assert!(louder(only(9, 12.0), 7_000.0, 16_000).abs() < 0.001);
    assert!((louder(only(8, 12.0), 8_000.0, 22_050) - 12.0).abs() < 0.05);
    assert!((louder(only(9, 12.0), 16_000.0, 44_100) - 12.0).abs() < 0.05);
}

#[test]
fn flat_bands_leave_each_sample_as_it_is() {
    let mut filters = Filters::new(RATE);
    assert!(filters.is_off());
    for i in 0..1_000 {
        let frame = [(i as f32 * 0.7).sin(), 1.0 / (i + 1) as f32];
        assert_eq!(filters.next(frame), frame);
    }
}

/// The most that a tone's slope changes from one sample to the next, while the
/// bands change as `change` says for each sample: a click would be far more
/// than the tone's own.
fn roughest(change: impl Fn(usize) -> Option<Bands>) -> f32 {
    let mut filters = Filters::new(RATE);
    let mut heard = Vec::new();
    for i in 0..RATE as usize {
        if let Some(bands) = change(i) {
            filters.go_to(bands, false);
        }
        let sample = (std::f32::consts::TAU * 62.5 * i as f32 / RATE as f32).cos() * 0.2;
        heard.push(filters.next([sample; 2])[0]);
    }
    let bend = |three: &[f32]| (three[0] - 2.0 * three[1] + three[2]).abs();
    heard.windows(3).map(bend).fold(0.0, f32::max)
}

#[test]
fn a_change_makes_no_click() {
    let loud = only(1, 12.0);
    // As a slider goes, a little each time, and in one go; on and off.
    let slider = roughest(|i| (i % 256 == 0).then(|| only(1, i as f32 / 4_000.0)));
    let once = roughest(|i| (i == 10_000).then_some(loud));
    let off = roughest(|i| match i {
        0 => Some(loud),
        20_000 => Some(Bands::default()),
        _ => None,
    });
    // The loudest tone's own, and the fade from the quiet one to it, as it
    // starts and ends.
    let own = 0.8 * (std::f32::consts::TAU * 62.5 / RATE as f32).powi(2);
    let fade = 0.6 / Filters::<2>::new(RATE).turn as f32;
    for (what, rough) in [("slider", slider), ("once", once), ("off", off)] {
        assert!(rough < own + fade, "{what}: {rough}, not {own} and {fade}");
    }
}

#[test]
fn a_change_takes_a_moment_and_then_its_done() {
    let mut filters = Filters::new(RATE);
    filters.go_to(only(3, 6.0), false);
    assert!(!filters.is_off());
    // Told another on the way, it gets there after.
    filters.next([0.1; 2]);
    filters.go_to(Bands::default(), false);
    for _ in 0..filters.turn {
        filters.next([0.1; 2]);
    }
    assert!(!filters.is_off(), "with the first bands");
    filters.go_to(Bands::default(), false);
    for _ in 0..filters.turn {
        filters.next([0.1; 2]);
    }
    assert!(filters.is_off());
}

/// Turned on again, it does not go on with a sound from before it was off.
#[test]
fn it_forgets_what_it_heard_before_it_was_off() {
    let mut filters = Filters::new(RATE);
    filters.go_to(only(0, 12.0), true);
    let low = |at: usize| (at as f32 * BAND_FREQUENCIES[0] * std::f32::consts::TAU / 48e3).sin();
    for at in 0..RATE as usize {
        filters.next([low(at); 2]);
    }
    filters.go_to(Bands::FLAT, false);
    while !filters.is_off() {
        filters.next([1.0; 2]);
    }
    filters.go_to(only(0, 12.0), false);
    for _ in 0..RATE {
        assert_eq!(filters.next([0.0; 2]), [0.0; 2]);
    }
}

/// New bands go on from the sound before, so a small change of a band is a small
/// change of the sound from the first sample on.
#[test]
fn a_small_change_of_a_band_changes_the_sound_as_little() {
    let (mut stays, mut turns) = (Filters::new(RATE), Filters::new(RATE));
    for filters in [&mut stays, &mut turns] {
        filters.go_to(only(0, -12.0), true);
    }
    let half = RATE as usize / 2;
    for at in 0..2 * half {
        if at == half {
            turns.go_to(only(0, -11.9), false);
        }
        let sample = (at as f32 * BAND_FREQUENCIES[0] * std::f32::consts::TAU / 48e3).cos();
        let [stays, turns] = [&mut stays, &mut turns].map(|filters| filters.next([sample; 2])[0]);
        assert!((stays - turns).abs() < 0.01, "{stays} and {turns} at {at}");
    }
}

/// After a reset, nothing is left of the sound before.
#[test]
fn a_reset_leaves_silence() {
    let mut filters = Filters::new(RATE);
    filters.go_to(only(0, 12.0), true);
    for _ in 0..1_000 {
        filters.next([1.0; 2]);
    }
    filters.go_to(only(4, 3.0), false);
    filters.reset();
    assert_eq!(filters.next([0.0; 2]), [0.0; 2]);
    assert!(!filters.is_off(), "still with its bands");
}

#[test]
fn gains_are_rounded_and_within_limits() {
    let bands = Bands::new([
        99.0,
        -99.0,
        f32::NAN,
        f32::INFINITY,
        0.04,
        -0.04,
        2.34,
        -2.36,
        12.0,
        -12.0,
    ]);
    let rounded = [12.0, -12.0, 0.0, 12.0, 0.0, 0.0, 2.3, -2.4, 12.0, -12.0];
    assert_eq!(bands.gains(), rounded);
    let signs = bands.gains().map(f32::is_sign_negative);
    assert_eq!(signs, rounded.map(|gain| gain < 0.0), "never -0");
    assert!(Bands::new([0.04; BANDS]).is_flat());
    assert!(!only(9, 0.1).is_flat());
}

#[test]
fn an_equalizer_thats_off_keeps_its_bands() {
    let mut equalizer = Equalizer {
        on: true,
        bands: only(2, 4.5),
    };
    assert_eq!(equalizer.heard(), only(2, 4.5));
    equalizer.on = false;
    assert_eq!(equalizer.heard(), Bands::default());
    let saved = serde_json::to_string(&equalizer).unwrap();
    assert_eq!(
        saved,
        r#"{"on":false,"bands":[0.0,0.0,4.5,0.0,0.0,0.0,0.0,0.0,0.0,0.0]}"#
    );
    assert_eq!(
        serde_json::from_str::<Equalizer>(&saved).unwrap(),
        equalizer
    );
}

#[test]
fn bands_that_are_wrong_are_refused_or_limited() {
    let read = |bands: &str| serde_json::from_str::<Bands>(bands);
    assert_eq!(
        read("[40,0,0,0,0,0,0,0,0,-40]").unwrap(),
        Bands::default().with_gain(0, 12.0).with_gain(9, -12.0)
    );
    for wrong in [
        "[]",
        "[1,2,3]",
        "[0,0,0,0,0,0,0,0,0,0,0]",
        "\"flat\"",
        "null",
    ] {
        assert!(read(wrong).is_err(), "{wrong}");
    }
}

/// Whatever the bands and the sound, what's heard stays within what the bands
/// can make of it, and the filters calm down in silence.
#[hegel::test]
fn no_bands_make_the_sound_run_away(tc: TestCase) {
    let rate = tc.draw(gs::sampled_from(vec![
        1_000, 8_000, 44_100, 48_000, 192_000,
    ]));
    let bands = |tc: &TestCase| {
        let gains = gs::floats::<f32>().min_value(-12.0).max_value(12.0);
        let mut bands = Bands::default();
        for index in 0..BANDS {
            bands = bands.with_gain(index, tc.draw(&gains));
        }
        bands
    };
    let samples = tc.draw(
        gs::vecs(gs::floats::<f32>().min_value(-1.0).max_value(1.0))
            .min_size(1)
            .max_size(64),
    );
    let mut filters = Filters::new(rate);
    for _ in 0..tc.draw(gs::integers::<usize>().min_value(1).max_value(4)) {
        filters.go_to(bands(&tc), tc.draw(gs::booleans()));
        for sample in samples.iter().cycle().take(rate as usize / 10) {
            let [left, right] = filters.next([*sample, 0.0]);
            // Ten bands, each up to 12 dB, ring for a while at the most.
            assert!(left.abs() < 1_000.0, "{left}");
            assert_eq!(right, 0.0, "nothing of the other channel");
        }
    }
    let mut last = 0.0f32;
    for i in 0..rate as usize * 4 {
        let [left, _] = filters.next([0.0; 2]);
        if i > rate as usize * 3 {
            last = last.max(left.abs());
        }
    }
    assert!(last < 0.001, "{last}");
}
