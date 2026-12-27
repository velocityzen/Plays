use super::*;
use crate::webvtt::{Region, parse};

fn read(file: &str) -> Header {
    Header::read(file.as_bytes())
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

#[test]
fn a_cues_text_is_styled_and_placed_as_its_file_says() {
    let header = read("WEBVTT\n\nREGION\nid:r width:40%\n\nSTYLE\n::cue(#hi) { color: red }\n\n");
    let text = header.text("Hi", Some("hi"), Some("line:0")).unwrap();
    assert_eq!(text.spans[0].color, Some(0xFF_00_00));
    assert!(text.cue_box.is_some());
    assert_eq!(
        text.cue_box,
        CueBox::parse_with_regions("line:0", &header.regions)
    );
    let in_region = header.text("Hi", None, Some("region:r")).unwrap();
    assert!(
        in_region
            .cue_box
            .is_some_and(|cue_box| cue_box.region.is_some())
    );
    let plain = header.text("Hi", None, None).unwrap();
    assert_eq!((plain.spans[0].color, plain.cue_box), (None, None));
    assert_eq!(header.text("Hi", None, Some("x")).unwrap().cue_box, None);
    assert_eq!(header.text(" \n", None, None), None);
}

#[test]
fn a_style_or_region_line_anywhere_in_the_header_starts_its_block() {
    let header = read(
        "WEBVTT\nNOTE\na note\nSTYLE\n::cue { color: red }\nREGION\n\
         REGION\nid:r\n00:00.000 --> 00:01.000\nSTYLE\n::cue { color: blue }",
    );
    let text = parse("a", &header.sheet, None).unwrap();
    assert_eq!(text.spans[0].color, Some(0xFF_00_00));
    // The second REGION's lines are the first STYLE's, as no blank line
    // ends it.
    assert_eq!(header.regions.named("r"), None);
    let regions = read("WEBVTT\nNOTE\nREGION\nid:r\n00:00.000 --> 00:01.000").regions;
    assert_eq!(regions.named("r"), Some(Region::default()));
}

#[test]
fn lines_end_at_a_cr_an_lf_or_both() {
    let lines: Vec<_> = super::lines("a\rb\r\nc\n\nd\r\r\n").collect();
    assert_eq!(lines, ["a", "b", "c", "", "d", "", ""]);
    assert_eq!(super::lines("").collect::<Vec<_>>(), [""]);
}
