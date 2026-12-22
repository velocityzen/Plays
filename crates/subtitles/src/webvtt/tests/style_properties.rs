use hegel::generators as gs;
use hegel::{Generator, TestCase};

use super::*;
use crate::webvtt::parse;

/// A share of 255 as a percentage, to a ten thousandth of one.
fn percent(of: u32) -> String {
    format!("{:.4}%", f64::from(of) * 100.0 / 255.0)
}

/// A colour of channels `rgb` and `alpha` as CSS writes it: in hex, in
/// `rgba()` with an alpha of a fraction, in `rgb()` with one after a
/// slash as a percentage, its channels percentages, or with no alpha
/// where it's opaque.
#[hegel::composite]
fn written(tc: &TestCase, rgb: u32, alpha: u8) -> String {
    let [r, g, b] = [rgb >> 16, rgb >> 8 & 0xFF, rgb & 0xFF];
    let alpha = u32::from(alpha);
    let mut forms = vec![
        format!("#{rgb:06x}{alpha:02X}"),
        format!("rgba({r}, {g}, {b}, {})", alpha as f32 / 255.0),
        format!("RGB({r} {g} {b} / {})", percent(alpha)),
        format!(
            "rgba({},{},{},{})",
            percent(r),
            percent(g),
            percent(b),
            percent(alpha)
        ),
    ];
    if alpha == 0xFF {
        forms.extend([format!("#{rgb:06x}"), format!("rgb({r},{g},{b})")]);
    }
    tc.draw(gs::sampled_from(forms))
}

#[hegel::test]
fn a_rules_colour_and_background_go_to_what_it_matches(tc: TestCase) {
    let class = tc.draw(gs::from_regex(r"[a-z][a-z0-9_\-]{0,8}").fullmatch(true));
    let rgb = tc.draw(gs::integers::<u32>().max_value(0xFF_FFFF));
    let behind = tc.draw(gs::integers::<u32>().max_value(0xFF_FFFF));
    // Any alpha: none is no background at all.
    let alpha = tc.draw(gs::integers::<u8>());
    let css = format!(
        "::cue(.{class}) {{ color: {}; background-color: {} }}",
        tc.draw(written(rgb, 0xFF)),
        tc.draw(written(behind, alpha)),
    );
    let sheet = Sheet::parse(&css);
    let text = parse(&format!("<c.{class}>x</c>y"), &sheet, None).unwrap();
    let [matched, other] = &text.spans[..] else {
        panic!("{css}: {:?}", text.spans);
    };
    assert_eq!(matched.color, Some(rgb), "{css}");
    assert_eq!(
        matched.background,
        (alpha > 0).then_some(behind << 8 | u32::from(alpha)),
        "{css}"
    );
    assert_eq!((other.color, other.background), (None, None));
}

#[hegel::test]
fn colours_read_back_as_css_writes_them(tc: TestCase) {
    let rgb = tc.draw(gs::integers::<u32>().max_value(0xFF_FFFF));
    let alpha = tc.draw(gs::integers::<u8>());
    let written = tc.draw(written(rgb, alpha));
    assert_eq!(color(&written), Some((rgb, alpha)), "{written}");
    // A digit each, each meaning itself twice.
    let [r, g, b, a] = [(); 4].map(|()| tc.draw(gs::integers::<u32>().max_value(15)));
    let doubled = (r << 16 | g << 8 | b) * 0x11;
    assert_eq!(color(&format!("#{r:x}{g:X}{b:x}")), Some((doubled, 0xFF)));
    let short = format!("#{r:x}{g:x}{b:x}{a:X}");
    assert_eq!(color(&short), Some((doubled, (a * 0x11) as u8)));
}

/// A colour in hex of a number of digits CSS doesn't write, or with
/// other than hex digits, or `rgb()` with fewer than three channels or
/// one not a number, is none.
#[hegel::test]
fn colours_not_as_css_writes_them_are_none(tc: TestCase) {
    let digits = tc.draw(
        gs::from_regex(r"[0-9a-fA-F]{0,2}|[0-9a-fA-F]{5}|[0-9a-fA-F]{7}|[0-9a-fA-F]{9,10}|[0-9a-f]{2}[g-z][0-9a-f]{3}")
            .fullmatch(true),
    );
    assert_eq!(color(&format!("#{digits}")), None, "#{digits}");
    let [r, g] = [(); 2].map(|()| tc.draw(gs::integers::<u8>()));
    for written in [
        format!("rgb({r}, {g})"),
        format!("rgba({r}, {g}, x)"),
        "rgb()".to_owned(),
    ] {
        assert_eq!(color(&written), None, "{written}");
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

/// Up to eight pieces of CSS, the marks it's read by and letters of one to
/// four bytes, in any order.
#[hegel::composite]
fn pieces(tc: &TestCase, marks: &'static [&'static str]) -> String {
    let piece = hegel::one_of!(
        gs::sampled_from(marks.to_vec()).map(str::to_owned),
        gs::sampled_from(vec!["a", "é", "游", "ゴシック", "😀", " "]).map(str::to_owned),
        gs::text().max_size(4),
    );
    tc.draw(gs::vecs(piece).max_size(8)).concat()
}

/// Rules whose selectors and declarations are of any letters among the
/// marks they're read by: each is read or dropped, never more than that.
#[hegel::test]
fn a_rule_of_any_letters_is_read_or_dropped(tc: TestCase) {
    let origin = tc.draw(pieces(&[
        "*", "|", ".", "#", "[", "]", ":not(", ")", ",", "\\", "'",
    ]));
    let target = tc.draw(pieces(&[
        "v",
        "c",
        "*",
        ".",
        "#",
        "[voice]",
        "[lang='游']",
        "[voice=",
        "]",
        ":past",
        ")",
        ",",
        "\\",
        "\"",
    ]));
    let name = tc.draw(gs::sampled_from(vec![
        "color",
        "background",
        "background-color",
        "font-size",
        "font-family",
        "font-weight",
        "font-style",
        "text-decoration",
    ]));
    let value = tc.draw(pieces(&[
        "!important",
        "!",
        "important",
        "#",
        "rgb(",
        ")",
        "%",
        "em",
        "gray",
        "'",
        "\"",
        ",",
        ";",
    ]));
    let css = format!("{origin}::cue({target}) {{ {name}: {value} }}");
    let sheet = Sheet::parse(&css);
    let text = parse("<v.a 游>x</v>y", &sheet, Some("1")).expect("text");
    crate::cue::properties::assert_well_formed(&text);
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
