use super::*;

#[test]
fn a_style_keeps_its_numbers_in_their_ranges() {
    let wild = SubtitleStyle {
        size: 9.0,
        background_opacity: -1.0,
        position: 0.9,
        ..SubtitleStyle::default()
    };
    let clamped = wild.clamped();
    assert_eq!(
        (clamped.size, clamped.background_opacity, clamped.position),
        (2.0, 0.0, 0.4)
    );
    let small = SubtitleStyle {
        size: 0.1,
        background_opacity: 3.0,
        position: -1.0,
        ..SubtitleStyle::default()
    }
    .clamped();
    assert_eq!(
        (small.size, small.background_opacity, small.position),
        (0.5, 1.0, 0.0)
    );
    // Not a number: as it is by default.
    let default = SubtitleStyle::default();
    let lost = SubtitleStyle {
        size: f32::NAN,
        background_opacity: f32::INFINITY,
        position: f32::NEG_INFINITY,
        ..default.clone()
    }
    .clamped();
    assert_eq!(lost, default);
    // What isn't a number is kept.
    let named = SubtitleStyle {
        font: "Georgia".to_owned(),
        edge: SubtitleEdge::Shadow,
        ..default
    };
    assert_eq!(named.clamped(), named);
}

#[test]
fn a_color_is_written_as_hex_and_read_only_so() {
    let written = serde_json::to_string(&Rgb(0x00d60a)).unwrap();
    assert_eq!(written, r##""#00d60a""##);
    let read = |text: &str| serde_json::from_str::<Rgb>(text).ok();
    assert_eq!(read(r##""#FFD60A""##), Some(Rgb(0xffd60a)));
    assert_eq!(read(r#"" 0a84ff ""#), Some(Rgb(0x0a84ff)));
    for wrong in [
        r#""red""#,
        r##""#fff""##,
        r##""#1234567""##,
        r##""#+12345""##,
        "12",
    ] {
        assert_eq!(read(wrong), None, "{wrong}");
    }
    // Past its 24 bits, only those are written.
    assert_eq!(
        serde_json::to_string(&Rgb(0x1ff_ffff)).unwrap(),
        r##""#ffffff""##
    );
}

#[test]
fn a_color_has_one_hash_at_most() {
    let read = |text: &str| serde_json::from_str::<Rgb>(text).ok();
    assert_eq!(read(r##""#000000""##), Some(Rgb(0)));
    assert_eq!(read(r#""000000""#), Some(Rgb(0)));
    for wrong in [
        r###""##000000""###,
        r####"" ###ffcc00 ""####,
        r##""#0000#0""##,
    ] {
        assert_eq!(read(wrong), None, "{wrong}");
    }
}

#[test]
fn weights_are_as_fonts_number_them() {
    let weights = [
        SubtitleWeight::Regular,
        SubtitleWeight::Medium,
        SubtitleWeight::Bold,
    ];
    assert_eq!(weights.map(SubtitleWeight::value), [400.0, 500.0, 700.0]);
}
