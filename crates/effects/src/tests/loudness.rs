use super::*;

/// `seconds` of a tone of 1 kHz at `decibels` of full scale in `rate`, in both
/// channels.
fn tone(decibels: f64, seconds: f64, rate: u32) -> Vec<f32> {
    tone_of(1000.0, decibels, seconds, rate)
}

/// As `tone`, of `hertz`.
fn tone_of(hertz: f64, decibels: f64, seconds: f64, rate: u32) -> Vec<f32> {
    let level = 10.0f64.powf(decibels / 20.0);
    (0..(f64::from(rate) * seconds) as usize)
        .flat_map(|at| {
            let turn = 2.0 * PI * hertz * at as f64 / f64::from(rate);
            [(level * turn.sin()) as f32; CHANNELS]
        })
        .collect()
}

/// The loudness of `parts`, one after another, in `rate`.
fn measured(parts: &[(f64, f64)], rate: u32) -> Option<f32> {
    let mut meter = LoudnessMeter::new(rate);
    for &(decibels, seconds) in parts {
        meter.feed(&tone(decibels, seconds, rate));
    }
    meter.loudness()
}

/// The signals EBU Tech 3341 checks a meter with, and what it says of each,
/// within the 0.1 LU it allows.
#[test]
fn it_reads_what_ebu_says_a_meter_reads() {
    let checks: [(&[(f64, f64)], f32); 5] = [
        (&[(-23.0, 20.0)], -23.0),
        (&[(-33.0, 20.0)], -33.0),
        // Quieter parts than the rest by more than 10 LU don't count.
        (&[(-36.0, 10.0), (-23.0, 60.0), (-36.0, 10.0)], -23.0),
        // Nor does silence.
        (
            &[
                (-72.0, 10.0),
                (-36.0, 10.0),
                (-23.0, 60.0),
                (-36.0, 10.0),
                (-72.0, 10.0),
            ],
            -23.0,
        ),
        (&[(-26.0, 20.0), (-20.0, 20.1), (-26.0, 20.0)], -23.0),
    ];
    for rate in [44_100, 48_000, 96_000] {
        for (parts, want) in checks {
            let is = measured(parts, rate).unwrap();
            assert!((is - want).abs() < 0.1, "{is} for {parts:?} at {rate}");
        }
    }
}

#[test]
fn silence_and_a_moment_of_sound_have_no_loudness() {
    assert_eq!(measured(&[], 48_000), None);
    assert_eq!(measured(&[(-200.0, 5.0)], 48_000), None);
    assert_eq!(measured(&[(-20.0, 0.39)], 48_000), None);
    assert!(measured(&[(-20.0, 0.41)], 48_000).is_some());
}

/// Parts of a file that aren't one after another make no block together.
#[test]
fn a_part_skipped_to_starts_anew() {
    let mut meter = LoudnessMeter::new(48_000);
    for _ in 0..4 {
        meter.feed(&tone(-20.0, 0.3, 48_000));
        meter.skip();
    }
    assert_eq!(meter.loudness(), None);
    meter.feed(&tone(-20.0, 1.0, 48_000));
    let is = meter.loudness().unwrap();
    assert!((is + 20.0).abs() < 0.2, "{is}");

    // Nor does what the filters hold of the part before make a sound.
    let mut meter = LoudnessMeter::new(48_000);
    meter.feed(&[1.0; 14_400 * CHANNELS]);
    meter.skip();
    meter.feed(&[0.0; 48_000 * CHANNELS]);
    assert_eq!(meter.loudness(), None);
}

/// Lows and highs are heard as less and more loud, and alike at any rate.
#[test]
fn a_tone_low_or_high_is_as_loud_at_any_rate() {
    let at = |hertz, rate| {
        let mut meter = LoudnessMeter::new(rate);
        meter.feed(&tone_of(hertz, -20.0, 1.0, rate));
        meter.loudness().unwrap()
    };
    let (low, middle, high) = (at(50.0, 48_000), at(1000.0, 48_000), at(4000.0, 48_000));
    assert!(low < middle - 1.0, "{low} against {middle}");
    assert!(high > middle + 2.0, "{high} against {middle}");
    for rate in [44_100, 96_000, 192_000] {
        assert!((at(50.0, rate) - low).abs() < 0.05, "{rate}");
        assert!((at(4000.0, rate) - high).abs() < 0.05, "{rate}");
    }
}

#[test]
fn sound_that_isnt_a_number_or_at_any_rate_leaves_it_measuring() {
    let mut meter = LoudnessMeter::new(48_000);
    meter.feed(&[f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.0]);
    meter.feed(&tone(-20.0, 5.0, 48_000));
    let is = meter.loudness().unwrap();
    assert!((is + 20.0).abs() < 0.1, "{is}");
    for rate in [1, 100, 3000, 768_000] {
        let mut meter = LoudnessMeter::new(rate);
        let sound: Vec<f32> = (0..rate * 4).map(|at| (at % 2) as f32 - 0.5).collect();
        meter.feed(&sound);
        assert!(meter.loudness().is_none_or(f32::is_finite), "at {rate}");
    }
}

#[test]
fn the_gain_brings_sound_to_one_loudness_but_very_quiet_sound() {
    assert_eq!(loudness_gain(-18.0), 1.0);
    for (loudness, decibels) in [(-8.0, -10.0), (-23.0, 5.0), (-30.0, 12.0), (-60.0, 12.0)] {
        let gain = 20.0 * loudness_gain(loudness).log10();
        assert!((gain - decibels).abs() < 1e-3, "{gain} for {loudness}");
    }
}
