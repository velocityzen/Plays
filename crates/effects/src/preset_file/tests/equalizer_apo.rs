use std::f64::consts::SQRT_2;

use super::super::tests::{near, read_bands};
use super::super::{BANDS, Bands, MAX_BAND_GAIN};
use super::*;

/// The gain at `hertz` of the one line `text`.
fn gain_at(text: &str, hertz: f64) -> f64 {
    let changes = read(text).unwrap();
    assert_eq!(changes.len(), 1, "{text}");
    changes[0].gain_at(hertz)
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
    let bands = read_bands(text).unwrap();
    let mut gains = [0.0; BANDS];
    (gains[0], gains[1], gains[5]) = (7.0, -2.6, 3.3);
    gains[9] = -MAX_BAND_GAIN;
    assert_eq!(bands, Bands::new(gains));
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
fn a_file_that_sets_nothing_the_bands_can_do_says_why() {
    let why = |text: &str| read_bands(text).unwrap_err();
    for nothing in [
        "",
        "Preamp: -6 dB",
        "# Filter 1: ON PK Fc 100 Hz Gain 3 dB Q 1",
        "Filter 1: OFF PK Fc 100 Hz Gain 3 dB Q 1\nFilter 2: ON None",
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
        let read = read_bands(&format!("Channel: {channels}\n{good}"));
        assert_eq!(read == Err(PresetFileError::Channels), apart, "{channels}");
    }
}
