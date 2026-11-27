use super::*;
use crate::ass::Script;

#[test]
fn reads_dialogue_lines() {
    let line = Dialogue::parse("12,3,Sign,Actor,0,15,0,,Hello, world");
    assert_eq!(
        line,
        Dialogue {
            read_order: Some(12),
            layer: 3,
            style: "Sign",
            margins: [None, Some(15.0), None],
            text: "Hello, world",
        }
    );
    // An older line's whole, with its Layer and times but no ReadOrder.
    let line = Dialogue::parse("Dialogue: 2,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hi, there");
    assert_eq!(
        (line.read_order, line.layer, line.style, line.text),
        (None, 2, "Default", "Hi, there")
    );
    // Too few fields to be a line: all of it is its text.
    let line = Dialogue::parse("Just words");
    assert_eq!(
        (line.read_order, line.layer, line.text),
        (None, 0, "Just words")
    );
    // Whole numbers as libass reads them.
    let line = Dialogue::parse(" -7x,0x10,Sign,,0,0,0,,Hi");
    assert_eq!((line.read_order, line.layer), (Some(-7), 16));
    let line = Dialogue::parse("Dialogue: Marked=0,0:00:01.00,0:00:02.00,Sign,,0,0,0,,Hi");
    assert_eq!((line.read_order, line.layer), (None, 0));
    // Any margin but 0 is the line's own.
    assert_eq!(
        Dialogue::parse("12,0,Sign,,-4,0,0x0A,,Hi").margins,
        [Some(-4.0), None, Some(10.0)]
    );
}

#[test]
fn a_line_is_read_in_the_fields_its_script_lists() {
    let fields = |format: &str| Script::parse(&format!("[Events]\nFormat: {format}"));
    let script = fields("Layer, Start, End, Style, Text");
    assert_eq!(
        Dialogue::of("3,0,Sign,Hello, world", &script),
        Dialogue {
            read_order: Some(3),
            layer: 0,
            style: "Sign",
            margins: [None; 3],
            text: "Hello, world",
        }
    );
    let script = fields("Layer, Start, End, Name, MarginV, Style, MarginL, Text");
    assert_eq!(
        Dialogue::of("3,1,Actor,30,Sign,-5,Hi", &script),
        Dialogue {
            read_order: Some(3),
            layer: 1,
            style: "Sign",
            margins: [Some(-5.0), None, Some(30.0)],
            text: "Hi",
        }
    );
    // In any case; an older line with its times.
    let script = fields("Marked, Start, End, STYLE, marginr, text");
    let line = Dialogue::of(
        "Dialogue: Marked=0,0:00:01.00,0:00:02.00,Sign,7,Hi",
        &script,
    );
    assert_eq!(
        (line.style, line.margins, line.text),
        ("Sign", [None, Some(7.0), None], "Hi")
    );
    // Without a text, or a Format line, FFmpeg's.
    let ffmpeg = "1,0,Sign,,0,8,0,,Hi, there";
    for script in [fields("Layer, Start, End, Style"), Script::parse("")] {
        assert_eq!(Dialogue::of(ffmpeg, &script), Dialogue::parse(ffmpeg));
    }
    // Those after the text are the text's.
    let line = Dialogue::of("1,0,Hi, there", &fields("Layer, Start, End, Text, Style"));
    assert_eq!((line.style, line.text), ("", "Hi, there"));
    // Too few for them, all of it is its text.
    let script = fields("Layer, Start, End, Style, Name, Text");
    assert_eq!(
        Dialogue::of("1,0,Sign", &script),
        Dialogue {
            read_order: None,
            layer: 0,
            style: "",
            margins: [None; 3],
            text: "1,0,Sign",
        }
    );
}
