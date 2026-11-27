use super::*;
use crate::ass::Script;

#[test]
fn reads_dialogue_lines() {
    let line = Dialogue::parse("12,0,Sign,Actor,0,15,0,,Hello, world");
    assert_eq!(
        line,
        Dialogue {
            style: "Sign",
            margins: [None, Some(15.0), None],
            text: "Hello, world",
        }
    );
    let line = Dialogue::parse("Dialogue: 0,0:00:01.00,0:00:02.00,Default,,0,0,0,,Hi, there");
    assert_eq!((line.style, line.text), ("Default", "Hi, there"));
    // Too few fields to be a line: all of it is its text.
    assert_eq!(Dialogue::parse("Just words").text, "Just words");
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
            style: "Sign",
            margins: [None; 3],
            text: "Hello, world",
        }
    );
    let script = fields("Layer, Start, End, Name, MarginV, Style, MarginL, Text");
    assert_eq!(
        Dialogue::of("3,0,Actor,30,Sign,-5,Hi", &script),
        Dialogue {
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
            style: "",
            margins: [None; 3],
            text: "1,0,Sign",
        }
    );
}
