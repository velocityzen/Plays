use std::ops::RangeInclusive;

use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::test]
fn a_style_clamped_is_in_range_and_stays_so(tc: TestCase) {
    // Any number, or one in its range half the time, as few are.
    let number = |range: RangeInclusive<f32>| {
        tc.draw(hegel::one_of!(
            gs::floats::<f32>().allow_nan(true).allow_infinity(true),
            gs::floats::<f32>()
                .min_value(*range.start())
                .max_value(*range.end())
        ))
    };
    let style = SubtitleStyle {
        size: number(SUBTITLE_SIZE_RANGE),
        background_opacity: number(0.0..=1.0),
        position: number(SUBTITLE_POSITION_RANGE),
        ..SubtitleStyle::default()
    };
    let clamped = style.clamped();
    assert!(SUBTITLE_SIZE_RANGE.contains(&clamped.size));
    assert!((0.0..=1.0).contains(&clamped.background_opacity));
    assert!(SUBTITLE_POSITION_RANGE.contains(&clamped.position));
    assert_eq!(clamped.clamped(), clamped);
    // Each in its range stays as it is.
    if SUBTITLE_SIZE_RANGE.contains(&style.size) {
        assert_eq!(clamped.size, style.size);
    }
    if (0.0..=1.0).contains(&style.background_opacity) {
        assert_eq!(clamped.background_opacity, style.background_opacity);
    }
    if SUBTITLE_POSITION_RANGE.contains(&style.position) {
        assert_eq!(clamped.position, style.position);
    }
}

#[hegel::test]
fn colours_read_back_as_written(tc: TestCase) {
    let rgb = Rgb(tc.draw(gs::integers::<u32>().max_value(0xFF_FFFF)));
    let written = serde_json::to_string(&rgb).unwrap();
    assert_eq!(serde_json::from_str::<Rgb>(&written).unwrap(), rgb);
    // Every field drawn, its numbers any finite ones, as JSON has no
    // others.
    let color = || Rgb(tc.draw(gs::integers::<u32>().max_value(0xFF_FFFF)));
    let number = || tc.draw(gs::floats::<f32>().allow_nan(false).allow_infinity(false));
    let style = SubtitleStyle {
        file_styles: tc.draw(gs::booleans()),
        font: tc.draw(gs::text().max_size(20)),
        weight: tc.draw(gs::sampled_from(vec![
            SubtitleWeight::Regular,
            SubtitleWeight::Medium,
            SubtitleWeight::Bold,
        ])),
        size: number(),
        color: rgb,
        edge: tc.draw(gs::sampled_from(vec![
            SubtitleEdge::None,
            SubtitleEdge::Outline,
            SubtitleEdge::Shadow,
        ])),
        edge_color: color(),
        background: color(),
        background_opacity: number(),
        area: tc.draw(gs::sampled_from(vec![
            SubtitleArea::Picture,
            SubtitleArea::Block,
        ])),
        position: number(),
    };
    let read: SubtitleStyle =
        serde_json::from_str(&serde_json::to_string(&style).unwrap()).unwrap();
    assert_eq!(read, style);
}

#[hegel::test]
fn any_colour_written_is_six_hex_digits_or_unread(tc: TestCase) {
    // Any text, or one near a color: spaced, after one or two `#`s or a
    // sign, with five to seven digits.
    let text = tc.draw(hegel::one_of!(
        gs::text().max_size(10),
        gs::from_regex(r"[ \t\n]{0,2}(#{0,2}|[+-])[0-9a-fA-F]{5,7}[ \t\n]{0,2}").fullmatch(true)
    ));
    let read = serde_json::from_str::<Rgb>(&serde_json::to_string(&text).unwrap());
    // `#rrggbb`, as the settings file has it, or without its `#`, spaces
    // around it left out.
    let color = text.trim().as_bytes();
    let digits = &color[color.len().saturating_sub(6)..];
    let hex = (color.len() == 6 || color.len() == 7 && color[0] == b'#')
        && digits.iter().all(u8::is_ascii_hexdigit);
    assert_eq!(read.is_ok(), hex, "{text:?}");
    if let Ok(read) = read {
        let digits = std::str::from_utf8(digits).unwrap();
        assert_eq!(read, Rgb(u32::from_str_radix(digits, 16).unwrap()));
    }
}
