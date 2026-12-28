use super::super::tests::{gain_at, near, read_bands};
use super::super::{Bands, PresetFormat};
use super::*;

/// The frequency that foobar2000 shows below each band, in Hz.
const SHOWN: [f64; BANDS] = [
    55.0, 77.0, 110.0, 156.0, 220.0, 311.0, 440.0, 622.0, 880.0, 1_200.0, 1_800.0, 2_500.0,
    3_500.0, 5_000.0, 7_000.0, 10_000.0, 14_000.0, 20_000.0,
];
/// Where its bands meet, from the source of its equalizer, SuperEQ.
const ENDS: [f64; BANDS - 1] = [
    65.406_392,
    92.498_606,
    130.812_78,
    184.997_21,
    261.625_57,
    369.994_42,
    523.251_13,
    739.988_4,
    1_046.502_3,
    1_479.976_8,
    2_093.004_5,
    2_959.953_6,
    4_186.009_1,
    5_919.907_2,
    8_372.018_1,
    11_839.814,
    16_744.036,
];

/// A file with these `gains`, each on a line that ends with `end`.
pub(in crate::preset_file) fn file(gains: [i32; BANDS], end: &str) -> String {
    gains.map(|gain| format!("{gain}{end}")).concat()
}

const GAINS: [i32; BANDS] = [9, 8, 7, 5, 3, 1, 0, 0, 0, -1, -2, -4, -6, -3, 0, 2, 20, -20];

#[test]
fn each_line_is_the_gain_of_a_band() {
    let text = file(GAINS, "\r\n");
    let changes = read(&text).unwrap();
    for (hertz, gain) in SHOWN.into_iter().zip(GAINS) {
        assert!(near(gain_at(&changes, hertz), gain.into(), 1e-9), "{hertz}");
    }
    assert!(near(gain_at(&changes, 20.0), 9.0, 1e-9), "below them all");
    for (index, end) in ENDS.into_iter().enumerate() {
        let read = lower_end(index + 1);
        assert!(near(read / end, 1.0, 1e-5), "{read} {end}");
        let sides = [end * 0.999, end * 1.001].map(|hertz| gain_at(&changes, hertz));
        let gains = [GAINS[index], GAINS[index + 1]].map(f64::from);
        assert!(near(sides[0], gains[0], 1e-9), "{end}");
        assert!(near(sides[1], gains[1], 1e-9), "{end}");
    }
}

#[test]
fn empty_lines_and_what_comes_after_the_bands_dont_count() {
    let text = file(GAINS, "\n");
    let bands = read_bands(&text);
    assert!(bands.is_ok());
    let spaced = format!("\u{feff}\n  \n{}", file(GAINS, " \n\n"));
    for same in [
        format!("{text}*made at home*"),
        format!("{text}7\n7\n"),
        text.trim_end().to_owned(),
        text.replace("9\n", "+9.0\n"),
        spaced,
    ] {
        assert_eq!(PresetFormat::of(same.as_bytes()), PresetFormat::Foobar2000);
        assert_eq!(read_bands(&same), bands, "{same}");
    }
    assert_eq!(read_bands(&file([0; BANDS], "\n")), Ok(Bands::FLAT));
}

#[test]
fn a_file_without_all_bands_says_why() {
    let text = file(GAINS, "\n");
    let short = text.rsplitn(3, '\n').last().unwrap();
    assert_eq!(read_bands(short), Err(PresetFileError::Damaged));
    assert_eq!(read_bands("3"), Err(PresetFileError::Damaged));
    for odd in ["loud", "nan", "inf", "3 4", "3 dB", "1e999"] {
        let text = text.replacen("\n5\n", &format!("\n\n{odd}\n"), 1);
        assert_eq!(read_bands(&text), Err(PresetFileError::Line(5)), "{odd}");
    }
}
