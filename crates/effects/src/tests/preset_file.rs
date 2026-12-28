use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// How much louder `bands` make the sound at each point, in decibels.
fn heard(bands: Bands) -> [f64; POINTS] {
    let bands: Vec<Filter> = (BAND_FREQUENCIES.into_iter().zip(bands.gains()))
        .map(|(hertz, gain)| Filter::band(hertz, gain))
        .collect();
    points().map(|at| bands.iter().map(|band| band.gain_at(at)).sum())
}

/// The gain at `hertz` of the one line `text`.
fn gain_at(text: &str, hertz: f64) -> f64 {
    let changes = read(text).unwrap();
    assert_eq!(changes.len(), 1, "{text}");
    changes[0].gain_at(hertz)
}

fn near(one: f64, other: f64, within: f64) -> bool {
    (one - other).abs() <= within
}

const LOUDER_BASS: [f32; BANDS] = [6.0, 5.5, 4.5, 3.0, 1.0, 0.0, 0.0, 0.0, -0.5, -12.0];

#[test]
fn the_bands_are_written_as_a_filter_each() {
    let text = Bands::new(LOUDER_BASS).to_preset_file();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 1 + BANDS);
    assert_eq!(lines[1], "Filter 1: ON PK Fc 31.25 Hz Gain 6.0 dB Q 1.414");
    assert_eq!(
        lines[10],
        "Filter 10: ON PK Fc 16000 Hz Gain -12.0 dB Q 1.414"
    );
    // As much quieter as the loudest frequency gets louder.
    let preamp: f64 = (lines[0].strip_prefix("Preamp: "))
        .and_then(|preamp| preamp.strip_suffix(" dB"))
        .and_then(|preamp| preamp.parse().ok())
        .unwrap();
    let peak = heard(Bands::new(LOUDER_BASS))
        .into_iter()
        .fold(0.0, f64::max);
    assert!(peak > 6.0, "bands next to each other add up: {peak}");
    assert!((-peak - 0.1..=-peak).contains(&preamp), "{preamp} {peak}");
    assert!(Bands::FLAT.to_preset_file().starts_with("Preamp: 0.0 dB\n"));
}

/// Filters at the bands, as other programs round them, are the bands exactly.
#[test]
fn filters_that_are_bands_are_read_as_they_are() {
    let text = "\u{feff}# made elsewhere\r\n\
                Preamp: -7.4 dB\r\n\
                Filter 1: ON PK Fc 31 Hz Gain 7.0 dB Q 1.41\r\n\
                Filter 2: ON PK Fc 63 Hz Gain -2.6 dB Q 1.41\r\n\
                Filter 3: OFF PK Fc 125 Hz Gain 9 dB Q 1.41\r\n\
                Filter 4: ON None\r\n\
                Filter  5:  on  peq  fc  1000Hz  gain  3.3dB  bw  oct  1\r\n\
                Filter: ON Modal Fc 16000 Hz Gain -20 dB Q 1.41 T60 target 100 ms\r\n";
    let bands = Bands::from_preset_file(text).unwrap();
    let mut gains = [0.0; BANDS];
    (gains[0], gains[1], gains[5]) = (7.0, -2.6, 3.3);
    gains[9] = -MAX_BAND_GAIN;
    assert_eq!(bands, Bands::new(gains));
}

/// Some editors start a file with a mark, which is not a part of its first
/// line.
#[test]
fn a_file_can_start_with_a_mark() {
    let filter = "Filter 1: ON PK Fc 1000 Hz Gain 3 dB Q 1.41";
    let marked = Bands::from_preset_file(&format!("\u{feff}{filter}"));
    assert_eq!(marked, Bands::from_preset_file(filter));
    assert!(marked.is_ok());
}

/// Two filters at one band are both heard, not only the last one.
#[test]
fn filters_at_the_same_band_add_up() {
    let filter = "Filter: ON PK Fc 1000 Hz Gain 3 dB Q 1.41\n";
    let gains = Bands::from_preset_file(&filter.repeat(2)).unwrap().gains();
    assert!(near(f64::from(gains[5]), 6.0, 0.5), "{gains:?}");
}

#[test]
fn a_filter_changes_the_sound_as_equalizer_apo_does() {
    let peak = "Filter 1: ON PK Fc 1000 Hz Gain 6 dB Q 4";
    assert!(near(gain_at(peak, 1000.0), 6.0, 0.001));
    assert!(near(gain_at(peak, 1133.0), 3.0, 0.1), "half of it");
    assert!(near(gain_at(peak, 100.0), 0.0, 0.01));
    let octave = "Filter: ON PEQ Fc 1000 Hz Gain -6 dB BW Oct 1";
    assert!(near(gain_at(octave, 1000.0), -6.0, 0.001));
    for edge in [1000.0 / SQRT_2, 1000.0 * SQRT_2] {
        assert!(near(gain_at(octave, edge), -3.0, 0.05), "{edge}");
    }
    for low in [
        "Filter: ON LSC Fc 300 Hz Gain 8 dB Q 0.7",
        "Filter: ON LS Fc 300 Hz Gain 8 dB",
        "Filter: ON LSC 10.8 dB Fc 300 Hz Gain 8 dB",
    ] {
        assert!(near(gain_at(low, 20.0), 8.0, 0.1), "{low}");
        assert!(near(gain_at(low, 300.0), 4.0, 0.01), "{low}");
        assert!(near(gain_at(low, 5000.0), 0.0, 0.1), "{low}");
    }
    for high in [
        "Filter: ON HSC Fc 1000 Hz Gain -8 dB Q 0.7",
        "Filter: ON HS Fc 1000 Hz Gain -8 dB",
        "Filter: ON HSC 12 dB Fc 1000 Hz Gain -8 dB",
    ] {
        assert!(near(gain_at(high, 50.0), 0.0, 0.1), "{high}");
        assert!(near(gain_at(high, 1000.0), -4.0, 0.01), "{high}");
        assert!(near(gain_at(high, 16_000.0), -8.0, 0.1), "{high}");
    }
}

/// Between two points a curve goes straight over the octaves, and outside of
/// all of them it's flat.
#[test]
fn a_curve_goes_from_point_to_point() {
    let curve = "GraphicEQ: 1600 -4; 100 2;400 4 ; ";
    for (hertz, gain) in [
        (20.0, 2.0),
        (100.0, 2.0),
        (200.0, 3.0),
        (400.0, 4.0),
        (800.0, 0.0),
        (1600.0, -4.0),
        (20_000.0, -4.0),
    ] {
        assert!(near(gain_at(curve, hertz), gain, 1e-9), "{hertz}");
    }
    assert!(near(gain_at("graphiceq: 0 3; 0 5", 50.0), 5.0, 1e-9));
}

#[test]
fn other_filters_and_curves_become_the_bands_closest_to_them() {
    for text in [
        "Filter 1: ON LSC Fc 105 Hz Gain 6.4 dB Q 0.70\n\
         Filter 2: ON PK Fc 8800 Hz Gain 5.1 dB Q 1.42\n\
         Filter 3: ON PK Fc 118 Hz Gain -3.1 dB Q 0.50\n\
         Filter 4: ON HSC Fc 10000 Hz Gain -2.1 dB Q 0.70",
        "GraphicEQ: 25 6; 40 4.5; 63 3; 100 1.5; 160 0; 250 0; 400 0; 630 0; 1000 0; 1600 0; \
         2500 0; 4000 0; 6300 1.5; 10000 3; 16000 3",
        "Preamp: -20 dB\nGraphicEQ: 20 -5; 20000 -5",
        "Filter 1: ON PK Fc 90 Hz Gain 4 dB Q 1\nGraphicEQ: 1000 0; 4000 3",
    ] {
        let changes = read(text).unwrap();
        let wanted = points().map(|at| changes.iter().map(|change| change.gain_at(at)).sum());
        let bands = Bands::from_preset_file(text).unwrap();
        for ((at, wanted), heard) in points().iter().zip(wanted).zip(heard(bands)) {
            // Outside of the bands, they can't follow it.
            if !(31.0..=16_000.0).contains(at) {
                continue;
            }
            let wanted: f64 = wanted;
            assert!(near(wanted, heard, 2.0), "{at}: {wanted} {heard}\n{text}");
        }
    }
}

#[test]
fn a_file_that_sets_nothing_the_bands_can_do_says_why() {
    let why = |text: &str| Bands::from_preset_file(text).unwrap_err();
    for nothing in [
        "",
        "Preamp: -6 dB",
        "# Filter 1: ON PK Fc 100 Hz Gain 3 dB Q 1",
        "Filter 1: OFF PK Fc 100 Hz Gain 3 dB Q 1\nFilter 2: ON None",
        "{\"max_volume\": 1.0}",
    ] {
        assert_eq!(why(nothing), PresetFileError::Nothing, "{nothing}");
    }
    let good = "Filter: ON PK Fc 100 Hz Gain 3 dB Q 1";
    for incomplete in [
        "Filter: PK Fc 100 Hz Gain 3 dB Q 1",
        "Filter: ON PK Gain 3 dB Q 1",
        "Filter: ON PK Fc 100 Hz Q 1",
        "Filter: ON PK Fc 100 Hz Gain 3 dB",
        "Filter: ON PK Fc 100 Hz Gain 3 dB Q",
        "Filter: ON PK Fc 1,000 Hz Gain 3 dB Q 1",
        "Filter: ON PK Fc 100 Hz Gain nan dB Q 1",
        "Filter: ON PK Fc 100 Hz Gain 1e999 dB Q 1",
        "GraphicEQ:",
        "GraphicEQ: ;;",
        "GraphicEQ: 100",
        "GraphicEQ: 100 3; 200 loud",
    ] {
        let text = format!("{good}\n{incomplete}\n{good}");
        assert_eq!(why(&text), PresetFileError::Line(2), "{incomplete}");
    }
    let filter = |name: &str| PresetFileError::Filter(name.to_owned());
    assert_eq!(why("Filter: ON LPQ Fc 100 Hz Q 0.4"), filter("LPQ"));
    assert_eq!(
        why("Filter: ON LS 6dB Fc 50 Hz Gain 7 dB"),
        filter("LS 6 dB")
    );
    let odd = format!("Filter: ON \u{7}é{} Fc 1 Hz", "X".repeat(99));
    assert_eq!(why(&odd), filter(&"X".repeat(16)));
    for (channels, apart) in [("L", true), ("2 C", true), ("all", false), (" ALL ", false)] {
        let read = Bands::from_preset_file(&format!("Channel: {channels}\n{good}"));
        assert_eq!(read == Err(PresetFileError::Channels), apart, "{channels}");
    }
    assert_eq!(
        PresetFileError::Line(2).to_string(),
        "line 2 isn't complete"
    );
}

/// Any bands: a gain of each in tenths of a decibel.
fn any_bands(tc: &TestCase) -> Bands {
    let gains = gs::integers::<i16>().min_value(-120).max_value(120);
    Bands::new(std::array::from_fn(|_| f32::from(tc.draw(&gains)) / 10.0))
}

/// What's written is read again exactly.
#[hegel::test]
fn bands_written_are_read_as_they_were(tc: TestCase) {
    let bands = any_bands(&tc);
    assert_eq!(Bands::from_preset_file(&bands.to_preset_file()), Ok(bands));
}

/// A curve that is what some bands sound like becomes those bands nearly.
#[hegel::test]
fn the_curve_of_bands_becomes_them_again(tc: TestCase) {
    let bands = any_bands(&tc);
    let curve: Vec<String> = (points().iter().zip(heard(bands)))
        .map(|(at, gain)| format!("{at} {gain}"))
        .collect();
    let again = Bands::from_preset_file(&format!("GraphicEQ: {}", curve.join(";"))).unwrap();
    for (gain, again) in bands.gains().iter().zip(again.gains()) {
        assert!((gain - again).abs() <= 1.0, "{bands:?} {again:?}");
    }
}

/// Whatever a file says, it's read without an end or a number that's none.
#[hegel::test]
fn no_file_is_too_odd_to_read(tc: TestCase) {
    let words = [
        "Filter",
        "Filter 1",
        "GraphicEQ",
        "Channel",
        "Preamp",
        ":",
        ": ON",
        "OFF",
        "PK",
        "PEQ",
        "LS",
        "LSC",
        "HS",
        "HSC",
        "LP",
        "None",
        "Fc",
        "Hz",
        "Gain",
        "dB",
        "Q",
        "BW",
        "Oct",
        ";",
        "#",
        "\n",
        "\r\n",
        "all",
        "0",
        "-0",
        "1",
        "1e300",
        "-1e300",
        "1e-300",
        "24000",
        "99999",
        "nan",
        "inf",
        "0.5",
        "12 dB",
        "é",
        "\u{feff}",
    ];
    let drawn: Vec<&str> = tc.draw(gs::vecs(gs::sampled_from(words.to_vec())).max_size(60));
    let whole = "Filter: ON";
    let kind = tc.draw(gs::sampled_from(vec![
        "PK", "LS", "HSC", "LSC 3 dB", "HSC 1e-9",
    ]));
    let width = tc.draw(gs::sampled_from(vec!["Q", "BW Oct"]));
    let number = gs::floats::<f64>().allow_nan(false).allow_infinity(false);
    let [hertz, gain, q] = std::array::from_fn(|_| tc.draw(&number));
    let text = format!(
        "{}\n{whole} {kind} Fc {hertz} Hz Gain {gain} dB {width} {q}",
        drawn.join(" ")
    );
    for text in [text.as_str(), text.lines().next_back().unwrap()] {
        if let Ok(bands) = Bands::from_preset_file(text) {
            for gain in bands.gains() {
                assert!(gain.abs() <= MAX_BAND_GAIN, "{text}: {bands:?}");
            }
        }
        for change in read(text).into_iter().flatten() {
            for at in points() {
                assert!(change.gain_at(at).is_finite(), "{at}: {change:?}");
            }
        }
    }
}
