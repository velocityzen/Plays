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

pub(super) fn near(one: f64, other: f64, within: f64) -> bool {
    (one - other).abs() <= within
}

/// How much louder `changes` together make the sound at `hertz`.
pub(super) fn gain_at(changes: &[Change], hertz: f64) -> f64 {
    changes.iter().map(|change| change.gain_at(hertz)).sum()
}

/// The bands that the file with this `text` says.
pub(super) fn read_bands(text: &str) -> Result<Bands, PresetFileError> {
    Bands::from_preset_file(text.as_bytes())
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

/// Some editors start a file with a mark, which is not a part of its first
/// line.
#[test]
fn a_file_can_start_with_a_mark() {
    let filter = "Filter 1: ON PK Fc 1000 Hz Gain 3 dB Q 1.41";
    let marked = read_bands(&format!("\u{feff}{filter}"));
    assert_eq!(marked, read_bands(filter));
    assert!(marked.is_ok());
}

#[test]
fn a_file_is_known_by_what_it_says() {
    let format = |file: &[u8]| PresetFormat::of(file);
    for (text, wanted) in [
        ("", PresetFormat::EqualizerApo),
        ("Preamp: -3 dB\n5\n", PresetFormat::EqualizerApo),
        ("5 bands\n", PresetFormat::EqualizerApo),
        ("-5\r\n", PresetFormat::Foobar2000),
        ("\n {", PresetFormat::EasyEffects),
        ("\u{feff}{", PresetFormat::EasyEffects),
        ("Winamp EQ library file v1.1", PresetFormat::Winamp),
        ("Winamp", PresetFormat::EqualizerApo),
    ] {
        assert_eq!(format(text.as_bytes()), wanted, "{text}");
    }
    assert_eq!(format(&[0xff, 0xfe, b'5']), PresetFormat::EqualizerApo);
    let written = Bands::new(LOUDER_BASS).to_preset_file();
    assert_eq!(format(written.as_bytes()), PresetFormat::EqualizerApo);
}

#[test]
fn a_reason_is_short_and_plain() {
    for (why, said) in [
        (
            PresetFileError::Nothing,
            "it has no filters of an equalizer",
        ),
        (PresetFileError::Damaged, "it's damaged or not complete"),
        (PresetFileError::Line(2), "line 2 can't be read"),
        (
            PresetFileError::Band("band7".to_owned()),
            "band7 can't be read",
        ),
        (
            PresetFileError::Channels,
            "its channels have different filters",
        ),
    ] {
        assert_eq!(why.to_string(), said);
    }
}

/// Two filters at one band are both heard, not only the last one.
#[test]
fn filters_at_the_same_band_add_up() {
    let filter = "Filter: ON PK Fc 1000 Hz Gain 3 dB Q 1.41\n";
    let gains = read_bands(&filter.repeat(2)).unwrap().gains();
    assert!(near(f64::from(gains[5]), 6.0, 0.5), "{gains:?}");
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
        let changes = equalizer_apo::read(text).unwrap();
        let wanted = points().map(|at| gain_at(&changes, at));
        let bands = read_bands(text).unwrap();
        for ((at, wanted), heard) in points().iter().zip(wanted).zip(heard(bands)) {
            // Outside of the bands, they can't follow it.
            if !(31.0..=16_000.0).contains(at) {
                continue;
            }
            assert!(near(wanted, heard, 2.0), "{at}: {wanted} {heard}\n{text}");
        }
    }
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
    assert_eq!(read_bands(&bands.to_preset_file()), Ok(bands));
}

/// A curve that is what some bands sound like becomes those bands nearly.
#[hegel::test]
fn the_curve_of_bands_becomes_them_again(tc: TestCase) {
    let bands = any_bands(&tc);
    let curve: Vec<String> = (points().iter().zip(heard(bands)))
        .map(|(at, gain)| format!("{at} {gain}"))
        .collect();
    let again = read_bands(&format!("GraphicEQ: {}", curve.join(";"))).unwrap();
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
        if let Ok(bands) = read_bands(text) {
            for gain in bands.gains() {
                assert!(gain.abs() <= MAX_BAND_GAIN, "{text}: {bands:?}");
            }
        }
        for change in equalizer_apo::read(text).into_iter().flatten() {
            for at in points() {
                assert!(change.gain_at(at).is_finite(), "{at}: {change:?}");
            }
        }
    }
}

/// A file with a few other bytes is read without harm, or not at all.
#[hegel::test]
fn no_byte_of_a_file_does_harm(tc: TestCase) {
    let files = [
        winamp::tests::file(&[("Entry1", [0, 9, 18, 27, 31, 32, 40, 50, 60, 63, 31])]),
        foobar2000::tests::file([-3; 18], "\r\n").into_bytes(),
        easy_effects::tests::preset().to_string().into_bytes(),
        Bands::new(LOUDER_BASS).to_preset_file().into_bytes(),
    ];
    let mut file = tc.draw(gs::sampled_from(files.to_vec()));
    let place = gs::integers::<usize>().max_value(file.len() - 1);
    let bytes = gs::sampled_from(b"\0\xff{}\"\n:-.,e019 ".to_vec());
    for place in tc.draw(gs::vecs(place).max_size(8)) {
        file[place] = tc.draw(&bytes);
    }
    if tc.draw(gs::booleans()) {
        file.truncate(tc.draw(gs::integers::<usize>().max_value(file.len())));
    }
    if let Ok(bands) = Bands::from_preset_file(&file) {
        for gain in bands.gains() {
            assert!(gain.abs() <= MAX_BAND_GAIN, "{bands:?}");
        }
    }
}
