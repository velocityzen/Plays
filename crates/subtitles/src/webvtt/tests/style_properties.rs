use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::webvtt::parse;

#[hegel::test]
fn a_rules_colour_and_background_go_to_what_it_matches(tc: TestCase) {
    let class = tc.draw(gs::from_regex(r"[a-z][a-z0-9_\-]{0,8}").fullmatch(true));
    let rgb = tc.draw(gs::integers::<u32>().max_value(0xFF_FFFF));
    let behind = tc.draw(gs::integers::<u32>().max_value(0xFF_FFFF));
    let alpha = tc.draw(gs::integers::<u8>().min_value(1));
    let css = format!(
        "::cue(.{class}) {{ color: #{rgb:06x}; background-color: rgba({}, {}, {}, {}) }}",
        behind >> 16,
        behind >> 8 & 0xFF,
        behind & 0xFF,
        f32::from(alpha) / 255.0,
    );
    let sheet = Sheet::parse(&css);
    let text = parse(&format!("<c.{class}>x</c>y"), &sheet, None).unwrap();
    let [matched, other] = &text.spans[..] else {
        panic!("{css}: {:?}", text.spans);
    };
    assert_eq!(matched.color, Some(rgb), "{css}");
    assert_eq!(
        matched.background,
        Some(behind << 8 | u32::from(alpha)),
        "{css}"
    );
    assert_eq!((other.color, other.background), (None, None));
}

#[hegel::test]
fn colours_read_back_as_css_writes_them(tc: TestCase) {
    let rgb = tc.draw(gs::integers::<u32>().max_value(0xFF_FFFF));
    let [r, g, b] = [rgb >> 16, rgb >> 8 & 0xFF, rgb & 0xFF];
    for written in [
        format!("#{rgb:06x}"),
        format!("#{rgb:06X}FF"),
        format!("rgb({r}, {g}, {b})"),
        format!("RGB({r} {g} {b})"),
        format!("rgba({r},{g},{b},1)"),
    ] {
        assert_eq!(color(&written), Some((rgb, 0xFF)), "{written}");
    }
}

#[hegel::test]
fn any_sheet_styles_any_cue_its_text_well_formed(tc: TestCase) {
    let css = tc.draw(gs::text().max_size(80));
    let sheet = Sheet::parse(&css);
    let payload = tc
        .draw(gs::from_regex(r"(<[a-z.0-9]{0,6}>|[a-z ]{0,4}|</[a-z]{0,2}>){0,6}").fullmatch(true));
    if let Some(text) = parse(&payload, &sheet, Some("1")) {
        crate::cue::properties::assert_well_formed(&text);
    }
}

#[hegel::test]
fn a_rule_applies_as_its_originating_elements_selector_matches_it(tc: TestCase) {
    // Each part of a compound selector matching the originating element,
    // and each not.
    let part = |matching: bool| {
        gs::sampled_from(if matching {
            vec![
                "",
                ":not(video)",
                ":not(.a, #b)",
                ":not(* > *)",
                ":not([c])",
            ]
        } else {
            vec!["video", ".a", "#b", "[c]", ":hover", ":not(*)", ":not(|*)"]
        })
    };
    let namespace = tc.draw(gs::sampled_from(vec!["", "*|", "|"]));
    let matching = tc.draw(gs::booleans());
    let first = tc.draw(part(true));
    let second = tc.draw(part(matching));
    let name = if second.starts_with(|c: char| c.is_ascii_alphabetic()) {
        ""
    } else {
        "*"
    };
    let origin = if namespace.is_empty() && name.is_empty() {
        format!("{second}{first}")
    } else if namespace.is_empty() {
        format!("{first}{second}")
    } else {
        format!("{namespace}*{first}{second}")
    };
    let target = tc.draw(gs::sampled_from(vec!["::cue", "::cue(c)", "::cue(.a)"]));
    let rgb = tc.draw(gs::integers::<u32>().max_value(0xFF_FFFF));
    let css = format!("{origin}{target} {{ color: #{rgb:06x} }}");
    let text = parse("<c.a>x</c>", &Sheet::parse(&css), None).unwrap();
    let color = matching.then_some(rgb);
    assert_eq!(text.spans[0].color, color, "{css}");
}
