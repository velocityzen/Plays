use super::*;

const RATE: u32 = 48_000;

/// The gain that `seconds` of sound at `level` ends with, after what
/// `compressor` heard before.
fn gain_after(compressor: &mut Compressor, level: f32, seconds: f64) -> f32 {
    let frames = (f64::from(RATE) * seconds) as usize;
    // As loud at every frame, and yet a sound.
    (0..frames).fold(1.0, |_, at| {
        let sample = if at % 2 == 0 { level } else { -level };
        compressor.next([sample; CHANNELS])
    })
}

fn on() -> Compressor {
    let mut compressor = Compressor::new(RATE);
    compressor.turn(true, true);
    compressor
}

fn decibels(gain: f32) -> f32 {
    20.0 * gain.log10()
}

#[test]
fn quiet_sound_gets_louder_and_loud_sound_quieter() {
    // At the threshold and below it's all turned up.
    for level in [-60.0, THRESHOLD] {
        let gain = decibels(gain_after(&mut on(), factor(level), 4.0));
        assert!((gain - MAKE_UP).abs() < 0.1, "{gain} at {level}");
    }
    // Over it, a quarter of what's over stays.
    for (level, want) in [(-14.0, -3.0), (0.0, -13.5)] {
        let gain = decibels(gain_after(&mut on(), factor(level), 4.0));
        assert!((gain - want).abs() < 0.1, "{gain} at {level}, not {want}");
    }
}

/// Louder sound is always heard louder, however much closer.
#[test]
fn louder_sound_stays_louder() {
    let heard = |level: i32| {
        let level = level as f32;
        level + gain_at(factor(level).powi(2))
    };
    for level in -80..0 {
        assert!(heard(level) < heard(level + 1), "at {level}");
    }
}

#[test]
fn it_turns_down_fast_and_up_slowly() {
    let mut compressor = on();
    let loud = gain_after(&mut compressor, 0.5, 1.0);
    let after = decibels(gain_after(&mut compressor, 0.001, 0.05));
    assert!(after < decibels(loud) + 4.0, "{after} soon after {loud}");
    let mut compressor = on();
    gain_after(&mut compressor, 0.001, 2.0);
    let after = decibels(gain_after(&mut compressor, 0.5, 0.05));
    assert!(after < decibels(loud) + 2.0, "{after} soon, not {loud}");
}

#[test]
fn silence_and_the_loudest_sound_have_a_gain() {
    for level in [0.0, 1.0, 1e10, f32::MAX] {
        let gain = gain_after(&mut on(), level, 1.0);
        assert!(gain.is_finite() && gain >= 0.0, "{gain} at {level}");
        assert!(decibels(gain) <= MAKE_UP + 0.01, "{gain} at {level}");
    }
}

#[test]
fn off_it_changes_nothing_and_turned_off_it_soon_does_not() {
    let mut compressor = Compressor::new(RATE);
    assert!(compressor.is_off());
    assert_eq!(gain_after(&mut compressor, 0.5, 0.1), 1.0);
    compressor.turn(true, false);
    assert!(!compressor.is_off());
    assert_ne!(gain_after(&mut compressor, 0.5, 0.5), 1.0);
    compressor.turn(false, false);
    assert!(!compressor.is_off(), "it goes evenly");
    assert_eq!(gain_after(&mut compressor, 0.5, TURN), 1.0);
    assert!(compressor.is_off());
}

/// Turned on again, it doesn't go by the sound it heard when it was on last.
#[test]
fn turned_on_again_it_starts_anew() {
    let mut again = on();
    gain_after(&mut again, 1.0, 1.0);
    again.turn(false, true);
    again.turn(true, true);
    let mut new = on();
    for _ in 0..1000 {
        assert_eq!(again.next([0.01; CHANNELS]), new.next([0.01; CHANNELS]));
    }
}

/// The gain moves a little with each frame, not in jumps, which would be heard
/// as noise.
#[test]
fn the_gain_moves_evenly() {
    let mut compressor = on();
    let gains: Vec<f32> = (0..RATE / 10)
        .map(|at| {
            let level = if at < RATE / 20 { 0.001 } else { 0.9 };
            compressor.next([level; CHANNELS])
        })
        .collect();
    for (at, pair) in gains.windows(2).enumerate() {
        let step = (pair[1] - pair[0]).abs();
        assert!(step < 0.01, "a step of {step} at {at}");
    }
}
