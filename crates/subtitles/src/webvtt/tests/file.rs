use super::*;
use crate::webvtt::{CueBox, Sheet};

/// Each cue's start, end and words.
fn shown(file: &str) -> Vec<(f64, f64, String)> {
    let file = File::read(file).unwrap();
    let cues = file.cues.into_iter();
    cues.map(|cue| (cue.start, cue.end, cue.text.text))
        .collect()
}

#[test]
fn a_file_of_no_blank_lines_reads_as_browsers_read_it() {
    // As web-platform-tests' embedded_style_selectors.vtt lays it out.
    let file = "WEBVTT\nNOTE\nA note, and no blank line after it.\nSTYLE\n\
                ::cue(b) { color: lime }\n::cue { font-size: 11px }\n\
                00:00:00.000 --> 00:00:05.000\n<v One>This <b>is</b> one\n\
                00:00:00.000 --> 00:00:05.000\n<v Two>And two";
    let read = File::read(file).unwrap();
    let texts: Vec<_> = read.cues.iter().map(|cue| cue.text.text.as_str()).collect();
    assert_eq!(texts, ["This is one", "And two"]);
    for cue in &read.cues {
        assert_eq!((cue.start, cue.end), (0.0, 5.0));
    }
    let colors: Vec<_> = read.cues[0]
        .text
        .spans
        .iter()
        .map(|span| span.color)
        .collect();
    assert_eq!(colors, [None, Some(0x00_FF_00), None]);
}

#[test]
fn a_cues_block_ends_at_a_blank_line_or_an_arrow() {
    let file = "WEBVTT - a title\nKind: captions\n\n\
                1\n00:01.000 --> 00:02.000\nfirst\nof two lines\n\n\n\
                00:02.000 --> 00:03.000\nsecond\n00:03.000 --> 00:04.000\nthird\n\n\
                NOTE\na note\n\n\
                00:04.000 --> 00:05.000 line:0 align:start\nfourth";
    assert_eq!(
        shown(file),
        [
            (1.0, 2.0, "first\nof two lines".to_owned()),
            (2.0, 3.0, "second".to_owned()),
            (3.0, 4.0, "third".to_owned()),
            (4.0, 5.0, "fourth".to_owned()),
        ]
    );
    let placed = File::read(file).unwrap().cues.pop().unwrap();
    assert_eq!(placed.text.cue_box, CueBox::parse("line:0 align:start"));
    // Lines ended by CRs, or CRs and LFs.
    for newline in ["\r", "\r\n"] {
        assert_eq!(shown(&file.replace('\n', newline)), shown(file));
    }
}

#[test]
fn a_cues_identifier_is_its_blocks_first_line() {
    let red = |file: &str| {
        let file = format!("WEBVTT\n{file}");
        let read = File::read(&file).unwrap();
        let cues = read.cues.iter();
        cues.map(|cue| cue.text.spans[0].color == Some(0xFF_00_00))
            .collect::<Vec<_>>()
    };
    let style = "\nSTYLE\n::cue(#x) { color: red }\n\n";
    assert_eq!(
        red(&format!(
            "{style}x\n00:00.000 --> 00:01.000\na\n\nx\n00:01.000 --> 00:02.000\nb"
        )),
        [true, true]
    );
    // A cue after a NOTE's line, a cue's text, or a block's second line.
    assert_eq!(
        red(&format!("{style}NOTE\nx\n00:00.000 --> 00:01.000\na")),
        [false]
    );
    assert_eq!(
        red(&format!(
            "{style}00:00.000 --> 00:01.000\nx\n00:01.000 --> 00:02.000\nb\n\n\
             y\nx\n00:02.000 --> 00:03.000\nc"
        )),
        [false, false, false]
    );
}

#[test]
fn a_block_that_isnt_a_cue_is_passed_over() {
    let file = "WEBVTT\n\n\
                00:00.000 --> 00:01\nbad timings\n\n\
                an identifier\nno timings\n00:01.000 --> 00:02.000\nafter\n\n\
                00:02.000 --> 00:02.000\nof no length\n\n\
                00:03.000 --> 00:02.500\nending before it starts\n\n\
                00:04.000 --> 00:05.000\n \n\n\
                00:05.000 --> 00:06.000\n\n\
                STYLE\n::cue { color: red }\n\n\
                00:06.000 --> 00:07.000\nlast";
    assert_eq!(
        shown(file),
        [
            (1.0, 2.0, "after".to_owned()),
            (6.0, 7.0, "last".to_owned())
        ]
    );
    // A STYLE block after a cue, which styles nothing.
    let read = File::read(file).unwrap();
    assert_eq!(read.header, Header::default());
    assert_eq!(read.cues[1].text.spans[0].color, None);
}

#[test]
fn cues_are_put_in_the_order_they_start_those_starting_together_the_last_to_end_first() {
    let file = "WEBVTT\n\n\
                00:03.000 --> 00:04.000\nc\n\n\
                00:01.000 --> 00:02.000\na\n\n\
                00:03.000 --> 00:05.000\nd\n\n\
                00:01.000 --> 00:03.000\nb\n\n\
                00:05.000 --> 00:06.000\ne\n\n\
                00:05.000 --> 00:06.000\nf";
    let words: Vec<_> = shown(file).into_iter().map(|cue| cue.2).collect();
    // Those ending together too in their file's order.
    assert_eq!(words, ["b", "a", "d", "c", "e", "f"]);
}

#[test]
fn only_what_starts_as_webvtt_is_read() {
    for file in ["\u{FEFF}WEBVTT", "WEBVTT", "WEBVTT\tx", "WEBVTT\r\n"] {
        assert_eq!(File::read(file), Some(File::default()), "{file:?}");
    }
    for file in [
        "",
        "WEBVTTX",
        " WEBVTT",
        "webvtt",
        "1\n00:00:01,000 --> 00:00:02,000\nx",
    ] {
        assert_eq!(File::read(file), None, "{file:?}");
    }
    let header = File::read("WEBVTT\n\nREGION\nid:r\n\nSTYLE\n::cue { color: red }")
        .unwrap()
        .header;
    assert!(header.regions.named("r").is_some());
    assert_ne!(header.sheet, Sheet::default());
}

#[test]
fn timestamps_are_read_as_the_spec_has_them() {
    let read = |text| timestamp(text).map(|(time, rest)| (time, rest.to_owned()));
    let at = |time: f64, rest: &str| Some((time, rest.to_owned()));
    assert_eq!(read("00:01.500"), at(1.5, ""));
    assert_eq!(read("59:59.999 -->"), at(3599.999, " -->"));
    assert_eq!(read("01:00:01.500"), at(3601.5, ""));
    assert_eq!(read("1:00:00.000"), at(3600.0, ""));
    assert_eq!(read("100:00:00.250x"), at(360_000.25, "x"));
    for wrong in [
        "",
        "a",
        "60:00.000",
        "100:00.000",
        "00:60.000",
        "00:00:60.000",
        "00:00.00",
        "0:00.000",
        "00:0.000",
        "00:00.0000",
        "00.000",
        "00:00,000",
        "00:00:00:00.000",
    ] {
        assert_eq!(read(wrong), None, "{wrong:?}");
    }
    assert_eq!(
        timings(" \t00:01.000\t-->  00:02.000  line:0 align:start \x0C"),
        Some((1.0, 2.0, "line:0 align:start"))
    );
    assert_eq!(timings("00:01.000-->00:02.000"), Some((1.0, 2.0, "")));
    for wrong in ["00:01.000 -> 00:02.000", "00:01.000 --> ", "--> 00:02.000"] {
        assert_eq!(timings(wrong), None, "{wrong:?}");
    }
}

/// A file of arrows alone has no cues, so no more room is made for them
/// than for a film's; and more cues than that are all read.
#[test]
fn room_is_made_for_no_more_cues_than_a_film_has() {
    let arrows = format!("WEBVTT\n\n{}", "-->\n".repeat(10 * ROOM));
    let file = File::read(&arrows).unwrap();
    assert_eq!(file.cues, []);
    assert!(file.cues.capacity() <= ROOM, "{}", file.cues.capacity());
    let cue = "00:01.000 --> 00:02.000\nx\n\n";
    let cues = format!("WEBVTT\n\n{}", cue.repeat(ROOM + 1));
    assert_eq!(File::read(&cues).unwrap().cues.len(), ROOM + 1);
}
