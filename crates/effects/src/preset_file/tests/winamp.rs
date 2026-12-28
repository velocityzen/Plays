use super::super::tests::{gain_at, near};
use super::super::{Bands, PresetFormat};
use super::*;

/// A file with a preset for each of `presets`: its name, and the byte of each
/// fader and of the preamp.
pub(in crate::preset_file) fn file(presets: &[(&str, [u8; 11])]) -> Vec<u8> {
    let mut file = [MARK, b"\x1a!--"].concat();
    for (name, faders) in presets {
        file.extend(name.bytes().chain(std::iter::repeat(0)).take(NAME));
        file.extend(faders);
    }
    file
}

const BASS: [u8; 11] = [0, 8, 16, 31, 31, 32, 32, 32, 47, 63, 5];

#[test]
fn each_fader_is_a_point_of_the_curve() {
    let file = file(&[("Entry1", BASS)]);
    assert_eq!(file.len(), 299, "as long as Winamp's");
    let changes = read(&file).unwrap();
    for (hertz, gain) in [
        (20.0, 12.0),
        (60.0, 12.0),
        (170.0, 8.952),
        (310.0, 5.905),
        (600.0, 0.0),
        (1_000.0, 0.0),
        (3_000.0, 0.0),
        (12_000.0, 0.0),
        (14_000.0, -5.905),
        (16_000.0, -12.0),
        (20_000.0, -12.0),
    ] {
        let read = gain_at(&changes, hertz);
        assert!(near(read, gain, 0.001), "{hertz}: {read}");
    }
}

/// The preamp is as low as it can be, and changes nothing.
#[test]
fn faders_in_the_middle_change_nothing() {
    for middle in [31, 32] {
        let mut faders = [middle; 11];
        faders[10] = BOTTOM;
        let bands = Bands::from_preset_file(&file(&[("Flat", faders)]));
        assert_eq!(bands, Ok(Bands::FLAT), "{middle}");
    }
}

/// The name isn't shown, so it can be anything that Windows wrote.
#[test]
fn a_name_can_be_in_any_encoding_or_empty() {
    let named = file(&[("Entry1", BASS)]);
    let bands = Bands::from_preset_file(&named);
    assert!(bands.is_ok());
    for name in [[0xcf, 0xee, 0xef], [0, 0, 0], [b'{', b'"', 0xff]] {
        let mut other = named.clone();
        other[HEADER..HEADER + 3].copy_from_slice(&name);
        assert_eq!(Bands::from_preset_file(&other), bands, "{name:x?}");
    }
}

#[test]
fn a_library_says_how_many_presets_it_has() {
    let mut library = file(&[("Rock", BASS), ("Pop", BASS), ("Jazz", BASS)]);
    assert_eq!(read(&library), Err(PresetFileError::Several(3)));
    let why = PresetFileError::Several(3).to_string();
    assert_eq!(why, "it has 3 presets, not one");
    // What comes after the last one is no preset.
    library.truncate(HEADER + PRESET);
    let one = read(&library);
    assert!(one.is_ok());
    for end in [vec![0; PRESET], b"Pop".to_vec()] {
        assert_eq!(read(&[&library[..], &end].concat()), one);
    }
}

#[test]
fn a_file_cut_short_is_damaged() {
    let whole = file(&[("Entry1", BASS)]);
    for end in MARK.len()..whole.len() {
        let cut = &whole[..end];
        assert_eq!(PresetFormat::of(cut), PresetFormat::Winamp);
        let damaged = Err(PresetFileError::Damaged);
        assert_eq!(Bands::from_preset_file(cut), damaged, "{end}");
    }
}

/// No fader is lower than the bottom.
#[test]
fn a_byte_that_no_fader_has_is_the_bottom() {
    for byte in [BOTTOM, 64, 255] {
        assert!(near(gain(byte), -TOP_GAIN, 1e-9), "{byte}");
    }
}
