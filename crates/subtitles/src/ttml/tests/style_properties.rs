use hegel::TestCase;
use hegel::generators as gs;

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
    let value = tc.draw(gs::from_regex(r"[^'<&]{0,16}").fullmatch(true));
    let read = style(&format!("tts:{name}='{value}'"));
    let over = read.and(&Style::default());
    assert_eq!(over, read);
    assert_eq!(Style::default().and(&read), read);
}
