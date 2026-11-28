use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::test]
fn a_style_clamped_is_in_range_and_stays_so(tc: TestCase) {
    let number = || gs::floats::<f32>().allow_nan(true).allow_infinity(true);
    let style = SubtitleStyle {
        size: tc.draw(number()),
        background_opacity: tc.draw(number()),
        position: tc.draw(number()),
        ..SubtitleStyle::default()
    };
    let clamped = style.clamped();
    assert!(SUBTITLE_SIZE_RANGE.contains(&clamped.size));
    assert!((0.0..=1.0).contains(&clamped.background_opacity));
    assert!(SUBTITLE_POSITION_RANGE.contains(&clamped.position));
    assert_eq!(clamped.clamped(), clamped);
    if SUBTITLE_SIZE_RANGE.contains(&style.size) {
        assert_eq!(clamped.size, style.size);
    }
}

#[hegel::test]
fn colours_read_back_as_written(tc: TestCase) {
    let rgb = Rgb(tc.draw(gs::integers::<u32>().max_value(0xFF_FFFF)));
    let written = serde_json::to_string(&rgb).unwrap();
    assert_eq!(serde_json::from_str::<Rgb>(&written).unwrap(), rgb);
    let style = SubtitleStyle {
        color: rgb,
        font: tc.draw(gs::text().max_size(20)),
        ..SubtitleStyle::default()
    };
    let read: SubtitleStyle =
        serde_json::from_str(&serde_json::to_string(&style).unwrap()).unwrap();
    assert_eq!(read, style);
}

#[hegel::test]
fn any_colour_written_is_six_hex_digits_or_unread(tc: TestCase) {
    let text = tc.draw(gs::text().max_size(10));
    let read = serde_json::from_str::<Rgb>(&serde_json::to_string(&text).unwrap());
    let hex = text.trim().trim_start_matches('#');
    let digits = hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit());
    assert_eq!(read.is_ok(), digits, "{text:?}");
}
