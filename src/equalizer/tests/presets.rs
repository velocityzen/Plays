use std::collections::HashSet;

use hegel::TestCase;
use hegel::generators as gs;

use super::*;

fn with(own: &[(&str, f32)]) -> OwnPresets {
    OwnPresets::holding(
        own.iter()
            .map(|&(name, gain)| (name, Bands::new([gain; BANDS]))),
    )
}

#[test]
fn each_preset_has_a_name_and_bands_of_its_own() {
    let listed = presets(&OwnPresets::default());
    let names: HashSet<String> = listed.iter().map(|p| p.name.to_lowercase()).collect();
    assert_eq!(names.len(), PRESETS.len());
    for (preset, (_, gains)) in listed.iter().zip(PRESETS) {
        assert_eq!(preset.bands.gains(), gains, "{}: as written", preset.name);
        assert!(!preset.own);
        let same = preset_of(preset.bands, &OwnPresets::default()).unwrap();
        assert_eq!(same.name, preset.name, "no other has its bands");
    }
    assert!(listed[0].bands.is_flat());
}

#[test]
fn the_users_presets_come_after_the_others_by_name() {
    let own = with(&[("Studio", 2.0), ("Kitchen", 1.0)]);
    let listed = presets(&own);
    let own: Vec<(&str, bool)> = (listed[PRESETS.len()..].iter())
        .map(|preset| (preset.name.as_str(), preset.own))
        .collect();
    assert_eq!(own, [("Kitchen", true), ("Studio", true)]);
}

#[test]
fn a_preset_is_found_by_its_name_or_its_bands() {
    let own = with(&[("Kitchen", 1.0), ("Like Flat", 0.0)]);
    let named = |name: &str| preset(name, &own).map(|preset| preset.name);
    assert_eq!(named("bass boost").as_deref(), Some("Bass Boost"));
    assert_eq!(named(" KITCHEN ").as_deref(), Some("Kitchen"));
    assert_eq!(named("Bass"), None);
    assert_eq!(named(""), None);
    let of = |gain: f32| preset_of(Bands::new([gain; BANDS]), &own).map(|p| p.name);
    assert_eq!(of(1.0).as_deref(), Some("Kitchen"));
    assert_eq!(of(0.0).as_deref(), Some("Flat"), "the first of them");
    assert_eq!(of(5.0), None);

    // Files can have names that are the same but for their case.
    let own = with(&[("ROOM", 1.0), ("Room", 2.0)]);
    for name in ["ROOM", "Room"] {
        assert_eq!(preset(name, &own).unwrap().name, name);
    }
}

#[test]
fn a_name_that_the_users_preset_cant_have_says_why() {
    assert_eq!(own_name("  My Room ").as_deref(), Ok("My Room"));
    let why = |name: &str| own_name(name).unwrap_err();
    assert_eq!(why("  "), "Type a name for the preset");
    assert_eq!(why("rock"), "Plays has a preset “Rock” already");
    let long = "A name has at most 63 bytes and no control characters";
    assert_eq!(why(&"a".repeat(64)), long);
    assert_eq!(why("My\u{7}Room"), long);
    assert!(own_name(&"a".repeat(63)).is_ok());
    let of_a_file = "A name has no slash and does not start with a dot";
    assert_eq!(why("Living/Room"), of_a_file);
    assert_eq!(why("../../plays"), of_a_file);
    assert_eq!(why(".hidden"), of_a_file);
    assert!(own_name("Vol. 2").is_ok());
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

/// Whatever the user calls a preset, if it's taken, the preset is found by that
/// name, which is the name of one file.
#[hegel::test]
fn a_name_taken_is_found_and_is_a_files(tc: TestCase) {
    let typed: String = tc.draw(gs::text().max_size(80));
    let Ok(name) = own_name(&typed) else {
        return;
    };
    assert_eq!(own_name(&name).as_ref(), Ok(&name), "as it is");
    let own = with(&[(&name, 4.0)]);
    let found = preset(&typed, &own).unwrap();
    assert_eq!((found.name.as_str(), found.own), (name.as_str(), true));

    let path = std::path::Path::new("presets").join(&name);
    assert_eq!(path.file_name(), Some(name.as_ref()));
}
