use super::*;

#[test]
fn a_still_is_at_a_time_or_a_frame() {
    for (given, at) in [
        ("0", At::Time(0.0)),
        ("90", At::Time(90.0)),
        ("90.5s", At::Time(90.5)),
        ("1:30", At::Time(90.0)),
        ("90:00", At::Time(5400.0)),
        ("1:02:03.5", At::Time(3723.5)),
        ("0:00.25s", At::Time(0.25)),
        ("0f", At::Frame(0)),
        ("2000f", At::Frame(2000)),
    ] {
        assert_eq!(still_at(given), Ok(at), "{given}");
    }
}

#[test]
fn a_still_is_at_nothing_else() {
    for given in [
        "", "s", "f", "-1", "+1", "1.5f", "-2f", "1:60", "1:75", "1:60:00", "1:2:3:4", "1.5:00",
        ":30", "1:", "1::0", ".5", "5.", "1e3", "inf", "NaN", "1 m", "ten",
    ] {
        assert!(still_at(given).is_err(), "{given}");
    }
}

/// `--tone-mapping` names each way a block tone maps as its commands do.
#[test]
fn tone_mapping_is_named_as_commands_name_it() {
    for tone in Tone::all() {
        let named = ToneMapping::from_str(tone.key(), false).map(ToneMapping::tone);
        assert_eq!(named, Ok(tone), "{}", tone.key());
    }
    assert_eq!(ToneMapping::value_variants().len(), Tone::all().count());
}

/// `--color-format` names each format a block reads video as, as its commands
/// do.
#[test]
fn a_color_format_is_named_as_commands_name_it() {
    for format in hdr::ColorFormat::ALL {
        let named = ColorFormat::from_str(format.key(), false).map(ColorFormat::colors);
        assert_eq!(named, Ok(format), "{}", format.key());
    }
    let count = ColorFormat::value_variants().len();
    assert_eq!(count, hdr::ColorFormat::ALL.len());
    assert!(ColorFormat::from_str("auto", false).is_err());
}
