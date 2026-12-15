use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::*;
use crate::ttml::xml::{Reader, Token};

/// What `<s {attributes}/>` says, `tts:` bound to TTML's styles.
fn style(attributes: &str) -> Style {
    let document = format!("<s xmlns:tts='http://www.w3.org/ns/ttml#styling' {attributes}/>");
    let mut reader = Reader::new(&document);
    let Some(Token::Start { attributes, .. }) = reader.next() else {
        panic!("a tag");
    };
    Style::read(&attributes, &mut Vec::new())
}

#[hegel::test]
fn colours_read_back_as_written(tc: TestCase) {
    let rgba = tc.draw(gs::integers::<u32>());
    let [r, g, b, a] = rgba.to_be_bytes();
    for written in [
        format!("#{rgba:08x}"),
        format!("#{rgba:08X}"),
        format!("rgba({r},{g},{b},{a})"),
        format!("rgba( {r} , {g} , {b} , {a} )"),
    ] {
        assert_eq!(color(&written), Some(rgba), "{written}");
        let read = style(&format!(
            "tts:color='{written}' tts:backgroundColor='{written}'"
        ));
        assert_eq!(read.color, Some(rgba >> 8));
        assert_eq!(read.background, Some((a > 0).then_some(rgba)), "{written}");
    }
    assert_eq!(color(&format!("#{:06x}", rgba >> 8)), Some(rgba | 0xFF));
    assert_eq!(color(&format!("rgb({r},{g},{b})")), Some(rgba | 0xFF));
}

#[hegel::test]
fn any_attributes_are_a_style(tc: TestCase) {
    let name = tc.draw(gs::sampled_from(vec![
        "color",
        "backgroundColor",
        "fontWeight",
        "fontStyle",
        "textDecoration",
        "textAlign",
        "visibility",
        "display",
        "displayAlign",
        "origin",
        "extent",
        "fontSize",
        "fontFamily",
    ]));
    // A value it takes, or any: few of those are.
    let values = match name {
        "color" | "backgroundColor" => vec![
            "#ff000080",
            "#00ff00",
            "rgb(1,2,3)",
            "rgba(1,2,3,0)",
            "red",
            "transparent",
        ],
        "fontWeight" => vec!["bold", "normal"],
        "fontStyle" => vec!["italic", "oblique", "reverseOblique", "normal"],
        "textDecoration" => vec![
            "none",
            "underline lineThrough",
            "noUnderline",
            "noLineThrough",
        ],
        "textAlign" => vec!["left", "start", "justify", "center", "right", "end"],
        "visibility" => vec!["hidden", "visible"],
        "display" => vec!["none", "auto"],
        "displayAlign" => vec!["before", "justify", "center", "after"],
        "origin" => vec!["auto", "10% 20%", "5px 6px", "1c 2c"],
        "extent" => vec!["auto", "contain", "cover", "50% 10%"],
        "fontSize" => vec!["1em", "50%", "12px", "1c", "10px 20px"],
        _ => vec!["Arial", "monospace", "'My Font', serif"],
    };
    let value = tc.draw(hegel::one_of!(
        gs::sampled_from(values).map(str::to_owned),
        gs::from_regex(r"[^'<&]{0,16}").fullmatch(true)
    ));
    let read = style(&format!("tts:{name}='{value}'"));
    let over = read.and(&Style::default());
    assert_eq!(over, read);
    assert_eq!(Style::default().and(&read), read);
}

/// A colour not as TTML writes one is none: three, five, seven or nine
/// hex digits, a channel past 255, or too many or too few of them.
#[hegel::test]
fn colours_not_as_ttml_writes_them_are_none(tc: TestCase) {
    let [r, g, b, a] = tc.draw(gs::integers::<u32>()).to_be_bytes();
    let past = tc.draw(gs::integers::<u32>().min_value(256).max_value(99_999));
    let digits = tc.draw(
        gs::from_regex(r"[0-9a-fA-F]{3}|[0-9a-fA-F]{5}|[0-9a-fA-F]{7}|[0-9a-fA-F]{9}")
            .fullmatch(true),
    );
    for written in [
        format!("#{digits}"),
        format!("rgba({past},{g},{b},{a})"),
        format!("rgba({r},{g},{b},{a},{r})"),
        format!("rgba({r},{g},{b})"),
        format!("rgb({r},{g},{b},{a})"),
        format!("rgb({r},{past},{b})"),
    ] {
        assert_eq!(color(&written), None, "{written}");
        let read = style(&format!("tts:color='{written}'"));
        assert_eq!(read.color, None, "{written}");
    }
}
