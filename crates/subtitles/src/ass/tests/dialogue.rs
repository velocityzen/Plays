use super::*;
use crate::ass::Script;
use crate::cue::{Scroll, ScrollDirection};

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
            effect: "",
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
        Dialogue::parse_with_script("3,0,Sign,Hello, world", &script),
        Dialogue {
            read_order: Some(3),
            layer: 0,
            style: "Sign",
            margins: [None; 3],
            effect: "",
            text: "Hello, world",
        }
    );
    let script = fields("Layer, Start, End, Name, MarginV, Style, MarginL, Text");
    assert_eq!(
        Dialogue::parse_with_script("3,1,Actor,30,Sign,-5,Hi", &script),
        Dialogue {
            read_order: Some(3),
            layer: 1,
            style: "Sign",
            margins: [Some(-5.0), None, Some(30.0)],
            effect: "",
            text: "Hi",
        }
    );
    // In any case; an older line with its times.
    let script = fields("Marked, Start, End, STYLE, marginr, text");
    let line = Dialogue::parse_with_script(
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
        assert_eq!(
            Dialogue::parse_with_script(ffmpeg, &script),
            Dialogue::parse(ffmpeg)
        );
    }
    // Those after the text are the text's.
    let line =
        Dialogue::parse_with_script("1,0,Hi, there", &fields("Layer, Start, End, Text, Style"));
    assert_eq!((line.style, line.text), ("", "Hi, there"));
    // Too few for them, all of it is its text.
    let script = fields("Layer, Start, End, Style, Name, Text");
    assert_eq!(
        Dialogue::parse_with_script("1,0,Sign", &script),
        Dialogue {
            read_order: None,
            layer: 0,
            style: "",
            margins: [None; 3],
            effect: "",
            text: "1,0,Sign",
        }
    );
}

#[test]
fn a_lines_effect_is_read_without_its_spaces_and_tabs() {
    let line = Dialogue::parse("0,0,Default,,0,0,0, \tBanner;5 ,Hi");
    assert_eq!((line.effect, line.text), ("Banner;5", "Hi"));
    let script = Script::parse("[Events]\nFormat: Layer, Start, End, EFFECT, Style, Text");
    let line = Dialogue::parse_with_script("0,0,Scroll up;1;2;3,Sign,Hi", &script);
    assert_eq!((line.effect, line.style), ("Scroll up;1;2;3", "Sign"));
    // Not one of the fields listed.
    let script = Script::parse("[Events]\nFormat: Layer, Start, End, Style, Text");
    assert_eq!(
        Dialogue::parse_with_script("0,0,Sign,Banner;5", &script).effect,
        ""
    );
}

/// How the Effect `effect` moves its line, in a script with more `info`.
fn scroll_in(effect: &str, info: &str) -> Option<Scroll> {
    let script = Script::parse(&format!("[Script Info]\n{info}\n"));
    Dialogue::parse(&format!("0,0,Default,,0,0,0,{effect},Hi")).scroll(&script)
}

fn scroll(effect: &str) -> Option<Scroll> {
    scroll_in(effect, "")
}

fn moving(direction: ScrollDirection, between: [f32; 2], delay: i32) -> Option<Scroll> {
    Some(Scroll {
        direction,
        between,
        delay,
        layout: None,
        since: 0,
    })
}

#[test]
fn banners_and_scrolls_are_read_as_libass_reads_them() {
    use ScrollDirection::{Down, Left, Right, Up};
    assert_eq!(scroll("Banner;5"), moving(Left, [0.0; 2], 5));
    assert_eq!(scroll("Banner;5;1"), moving(Right, [0.0; 2], 5));
    assert_eq!(scroll("Banner;5;0"), moving(Left, [0.0; 2], 5));
    // Its fade-away width passed over, and those after the fourth.
    assert_eq!(scroll("Banner;5;-2;30;1;1"), moving(Right, [0.0; 2], 5));
    assert_eq!(scroll("Banner;"), moving(Left, [0.0; 2], 0));
    assert_eq!(
        scroll("Scroll up;100;200;10"),
        moving(Up, [100.0, 200.0], 10)
    );
    assert_eq!(
        scroll("Scroll up;200;100;10"),
        moving(Up, [100.0, 200.0], 10)
    );
    assert_eq!(
        scroll("Scroll down;-5;360;1;9"),
        moving(Down, [-5.0, 360.0], 1)
    );
    // Too few for a scroll, others, and in another case.
    for still in [
        "",
        "Banner",
        "banner;5",
        "Banner 5",
        "Scroll up;100;200",
        "Scroll up",
        "scroll down;1;2;3",
        "Scroll left;1;2;3",
        "Scroll upward;1;2;3",
        "A Scroll down;1;2;3",
        "Banners;5",
        "Karaoke",
    ] {
        assert_eq!(scroll(still), None, "{still}");
    }
    // Its numbers as C's atoi reads them.
    let delay = |effect: &str| scroll(effect).unwrap().delay;
    assert_eq!(delay("Banner; \t+7px"), 7);
    assert_eq!(delay("Banner;-3.9"), -3);
    assert_eq!(delay("Banner;0x10"), 0);
    assert_eq!(delay("Banner;&H10"), 0);
    assert_eq!(delay("Banner;- 3"), 0);
    assert_eq!(delay("Banner;\r\n\x0b\x0c9"), 9);
    assert_eq!(delay("Banner;99999999999"), 99_999_999_999_i64 as i32);
    assert_eq!(delay("Banner;99999999999999999999"), i64::MAX as i32);
    assert_eq!(delay("Banner;-99999999999999999999"), i64::MIN as i32);
    assert_eq!(scroll("Banner;5;0x1"), moving(Left, [0.0; 2], 5));
    // In its LayoutRes, if it has both.
    let layout = "LayoutResX: 320\nLayoutResY: 180";
    assert_eq!(scroll_in("Banner;5", layout).unwrap().layout, Some(320.0));
    let up = scroll_in("Scroll up;1;2;3", layout).unwrap();
    assert_eq!(up.layout, Some(180.0));
    assert_eq!(
        scroll_in("Banner;5", "LayoutResX: 320").unwrap().layout,
        None
    );
}
