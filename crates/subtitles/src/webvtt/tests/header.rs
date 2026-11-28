use super::*;
use crate::webvtt::{Region, parse};

fn read(file: &str) -> Header {
    Header::read(file.as_bytes()).unwrap()
}

#[test]
fn style_blocks_before_the_first_cue_are_read() {
    let file = "\u{FEFF}WEBVTT\r\nKind: captions\r\n\r\n\
                STYLE \r\n::cue { color: red }\r\n\r\n\
                NOTE\r\n::cue { color: blue }\r\n\r\n\
                STYLES\n::cue { color: blue }\n\n\
                REGION\n::cue { color: blue }\n\n\
                STYLE\n/* A comment, { } */\n::cue(b) {\n  color: #0f0;\n\
                text-decoration: underline\nline-through;\n}\n\n\
                00:00.000 --> 00:01.000\n<b>a</b>\n\n\
                STYLE\n::cue { color: yellow }\n";
    let sheet = read(file).sheet;
    let text = parse("<b>a</b> b", &sheet, None).unwrap();
    let looks: Vec<_> = text
        .spans
        .iter()
        .map(|span| (span.color, span.underline && span.strikeout))
        .collect();
    // Its lines apart, as they're written.
    assert_eq!(looks, [(Some(0x00_FF_00), true), (Some(0xFF_00_00), false)]);
    assert_eq!(read("WEBVTT\n"), Header::default());
    // A block that never ends, but at the file's.
    let unclosed = read("WEBVTT\n\nSTYLE\n::cue { color: red").sheet;
    assert_eq!(
        parse("a", &unclosed, None).unwrap().spans[0].color,
        Some(0xFF_00_00)
    );
}

#[test]
fn region_blocks_before_the_first_cue_are_read() {
    let file = "WEBVTT\n\n\
                REGION\t\r\nid:low width:40%\r\nlines:2\r\n\r\n\
                NOTE\nid:note\n\n\
                REGIONS\nid:plural\n\n\
                STYLE\nid:style\n\n\
                REGION\nid:last\n00:00.000 --> 00:01.000\nx\n\n\
                REGION\nid:late\n";
    let regions = read(file).regions;
    let low = Region {
        width: 0.4,
        lines: 2,
        ..Region::default()
    };
    let named = ["low", "note", "plural", "style", "last", "late"].map(|id| regions.named(id));
    assert_eq!(
        named,
        [Some(low), None, None, None, Some(Region::default()), None]
    );
    // One that never ends, but at the file's.
    let unclosed = read("WEBVTT\n\nREGION\nid:open").regions;
    assert_eq!(unclosed.named("open"), Some(Region::default()));
}
