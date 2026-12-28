use std::collections::HashSet;

use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[test]
fn each_default_preset_has_a_name_and_bands_of_its_own() {
    let names: HashSet<String> = DEFAULT_PRESETS.map(|(name, _)| name.to_lowercase()).into();
    assert_eq!(names.len(), DEFAULT_PRESETS.len());
    for (index, (name, gains)) in DEFAULT_PRESETS.into_iter().enumerate() {
        assert_eq!(valid_name(name).as_deref(), Ok(name));
        assert_eq!(Bands::new(gains).gains(), gains, "{name}: as written");
        let mut before = DEFAULT_PRESETS[..index].iter();
        assert!(before.all(|(_, other)| *other != gains), "{name}: its own");
    }
}

#[test]
fn a_name_that_no_preset_can_have_says_why() {
    assert_eq!(valid_name("  My Room ").as_deref(), Ok("My Room"));
    let why = |name: &str| valid_name(name).unwrap_err();
    assert_eq!(why("  "), "Type a name for the preset");
    let long = "A name has at most 63 bytes and no control characters";
    assert_eq!(why(&"a".repeat(64)), long);
    assert_eq!(why("My\u{7}Room"), long);
    assert!(valid_name(&"a".repeat(63)).is_ok());
    let of_a_file = "A name has no slash and does not start with a dot";
    assert_eq!(why("Living/Room"), of_a_file);
    assert_eq!(why("../../plays"), of_a_file);
    assert_eq!(why(".hidden"), of_a_file);
    assert!(valid_name("Vol. 2").is_ok());
}

#[test]
fn a_gain_reads_with_its_sign() {
    for (gain, label) in [
        (0.0, "0 dB"),
        (3.0, "+3 dB"),
        (3.5, "+3.5 dB"),
        (-0.5, "−0.5 dB"),
        (-12.0, "−12 dB"),
    ] {
        assert_eq!(gain_label(gain), label);
    }
}

/// Whatever the user types, a name that's taken stays as it is, and is the name
/// of one file.
#[hegel::test]
fn a_valid_name_is_a_files(tc: TestCase) {
    let typed: String = tc.draw(gs::text().max_size(80));
    let Ok(name) = valid_name(&typed) else {
        return;
    };
    assert_eq!(valid_name(&name).as_ref(), Ok(&name), "as it is");
    let path = std::path::Path::new("presets").join(&name);
    assert_eq!(path.file_name(), Some(name.as_ref()));
}
