use super::*;
use crate::webvtt::parse;

/// A run of a cue's text, whether it's italic, bold, underlined and
/// struck out, its colour and what's behind it.
type Run = (String, [bool; 4], Option<u32>, Option<u32>);

/// The sheet of a file whose STYLE block is `css`.
fn sheet(css: &str) -> Sheet {
    let file = format!("WEBVTT\n\nSTYLE\n{css}\n\n00:00.000 --> 00:01.000\nx\n");
    Sheet::read(file.as_bytes()).unwrap()
}

/// The runs of a cue identified as `id` of `source` in a file of `css`.
fn styled(css: &str, (source, id): (&str, Option<&str>)) -> Vec<Run> {
    let text = parse(source, &sheet(css), id).expect(source);
    let mut at = 0;
    text.spans
        .iter()
        .map(|span| {
            let words = text.text[at..at + span.len].to_owned();
            at += span.len;
            (
                words,
                [span.italic, span.bold, span.underline, span.strikeout],
                span.color,
                span.background,
            )
        })
        .collect()
}

/// The colour of `<c.a.b>x</c>` in a cue identified as `#1`, by `css`.
fn color(css: &str) -> Option<u32> {
    styled(css, ("<c.a.b>x</c>", Some("1")))[0].2
}

/// What's behind the text of a cue, by its `background` declarations.
fn behind(declarations: &str) -> Option<u32> {
    styled(&format!("::cue {{ {declarations} }}"), ("x", None))[0].3
}

/// Whether text is italic, bold, underlined and struck out, by its
/// `declarations`.
fn flags(declarations: &str) -> [bool; 4] {
    styled(&format!("::cue {{ {declarations} }}"), ("x", None))[0].1
}

const PLAIN: [bool; 4] = [false; 4];
const BOLD: [bool; 4] = [false, true, false, false];

#[test]
fn style_blocks_before_the_first_cue_are_read() {
    let file = "\u{FEFF}WEBVTT\r\nKind: captions\r\n\r\n\
                STYLE \r\n::cue { color: red }\r\n\r\n\
                NOTE\r\n::cue { color: blue }\r\n\r\n\
                STYLES\n::cue { color: blue }\n\n\
                STYLE\n/* A comment, { } */\n::cue(b) {\n  color: #0f0;\n\
                text-decoration: underline\nline-through;\n}\n\n\
                00:00.000 --> 00:01.000\n<b>a</b>\n\n\
                STYLE\n::cue { color: yellow }\n";
    let sheet = Sheet::read(file.as_bytes()).unwrap();
    let text = parse("<b>a</b> b", &sheet, None).unwrap();
    let looks: Vec<_> = text
        .spans
        .iter()
        .map(|span| (span.color, span.underline && span.strikeout))
        .collect();
    // Its lines apart, as they're written.
    assert_eq!(looks, [(Some(0x00_FF_00), true), (Some(0xFF_00_00), false)]);
    assert_eq!(Sheet::read(&b"WEBVTT\n"[..]).unwrap(), Sheet::default());
    // A block that never ends, but at the file's.
    let unclosed = Sheet::read(&b"WEBVTT\n\nSTYLE\n::cue { color: red"[..]).unwrap();
    assert_eq!(
        parse("a", &unclosed, None).unwrap().spans[0].color,
        Some(0xFF_00_00)
    );
}

#[test]
fn rules_match_elements_by_name_class_and_attribute_and_cues_by_identifier() {
    let red = Some(0xFF_00_00);
    assert_eq!(color("::cue(.a) { color: red }"), red);
    assert_eq!(color("::cue(c.a.b) { color: red }"), red);
    assert_eq!(color("::cue(*.b) { color: red }"), red);
    assert_eq!(color("::cue(.c) { color: red }"), None);
    assert_eq!(color("::cue(.a.c) { color: red }"), None);
    assert_eq!(color("::cue(i.a) { color: red }"), None);
    // A cue by its identifier, its escapes read.
    assert_eq!(color(r"::cue(#\31) { color: red }"), red);
    assert_eq!(color(r"::cue(#\000031 ) { color: red }"), red);
    assert_eq!(color(r"::cue(#\2) { color: red }"), None);
    assert_eq!(
        styled(r"::cue(#\31 a) { color: red }", ("x", Some("1a")))[0].2,
        red
    );
    assert_eq!(
        styled(r"::cue(#a\.b) { color: red }", ("x", Some("a.b")))[0].2,
        red
    );
    // Of a voice, or a language, or with one.
    let spoken = |css: &str| styled(css, ("<v Esme Bell>a</v><lang en>b</lang>", None));
    let colors = |runs: Vec<Run>| -> Vec<_> { runs.into_iter().map(|run| run.2).collect() };
    assert_eq!(
        colors(spoken("::cue(v[voice=\"Esme Bell\"]) { color: red }")),
        [red, None]
    );
    assert_eq!(colors(spoken("::cue([voice='Bo']) { color: red }")), [None]);
    assert_eq!(colors(spoken("::cue([voice]) { color: red }")), [red, None]);
    assert_eq!(
        colors(spoken("::cue(lang[lang=en]) { color: red }")),
        [None, red]
    );
    assert_eq!(colors(spoken("::cue([lang]) { color: red }")), [None, red]);
    let classed = |css: &str| colors(styled(css, ("<v.x a]b>a</v>", None)));
    assert_eq!(classed("::cue(v.x[voice=\"a]b\"]) { color: red }"), [red]);
    assert_eq!(classed("::cue(v.x[voice=\"a\"]) { color: red }"), [None]);
    // Each of a list.
    assert_eq!(
        colors(spoken("::cue(v), ::cue(lang) { color: red }")),
        [red]
    );
    // None of those read otherwise.
    for selector in [
        "::cue(c b)",
        "::cue(c > b)",
        "::cue(:past)",
        "::cue(c:future)",
        "::cue(x)",
        "::cue(c#1)",
        "::cue([class~=a])",
        "::cue([title])",
        "video::cue",
        "::cue-region",
        "::cue(.a",
    ] {
        assert_eq!(
            color(&format!("{selector} {{ color: red }}")),
            None,
            "{selector}"
        );
    }
    assert_eq!(color("@media screen { ::cue { color: red } }"), None);
    assert_eq!(color("@import url(a.css);\n::cue(c) { color: red }"), red);
    assert_eq!(
        color("@media screen { ::cue { color: red } } ::cue(c) { color: red }"),
        red
    );
}

#[test]
fn rules_apply_by_specificity_then_order_over_what_tags_and_classes_say() {
    let (red, blue) = (Some(0xFF_00_00), Some(0x00_00_FF));
    assert_eq!(
        color("::cue(.a) { color: red } ::cue(c) { color: blue }"),
        red
    );
    assert_eq!(
        color("::cue(c) { color: blue } ::cue(.a) { color: red }"),
        red
    );
    assert_eq!(
        color("::cue(.b) { color: blue } ::cue(.a) { color: red }"),
        red
    );
    assert_eq!(
        color("::cue(.a.b) { color: blue } ::cue(c.a) { color: red }"),
        blue
    );
    assert_eq!(
        color("::cue(c) { color: blue } ::cue(*) { color: red }"),
        blue
    );
    let spoken = |css: &str| styled(css, ("<v Bo>a</v>", None))[0].2;
    assert_eq!(
        spoken("::cue([voice]) { color: red } ::cue(v) { color: blue }"),
        red
    );
    assert_eq!(
        color(r"::cue(#\31) { color: red } ::cue { color: blue }"),
        red
    );
    // An element's own over its cue's.
    assert_eq!(
        color(r"::cue(c) { color: blue } ::cue(#\31) { color: red }"),
        blue
    );
    // A file's over the spec's defaults, within each element.
    assert_eq!(
        styled(
            "::cue(.yellow) { color: blue } ::cue(b) { font-weight: normal }",
            ("<c.yellow>a<b>b</b></c>", None)
        ),
        [("ab".into(), PLAIN, blue, None)]
    );
    // What a cue's rules set, all its text has.
    assert_eq!(
        styled(
            "::cue { background-color: rgba(0, 0, 0, 0.5); font-style: italic }",
            ("a <b>b</b>", None)
        ),
        [
            (
                "a ".into(),
                [true, false, false, false],
                None,
                Some(0x00_00_00_80)
            ),
            (
                "b".into(),
                [true, true, false, false],
                None,
                Some(0x00_00_00_80)
            ),
        ]
    );
    // A later declaration over an earlier; one that doesn't read, not.
    assert_eq!(color("::cue(c) { color: red; COLOR: blue }"), blue);
    assert_eq!(color("::cue(c) { color: red; color: bluish }"), red);
}

#[test]
fn colours_are_read_as_css_writes_them() {
    for (value, rgb) in [
        ("#f00", 0xFF_00_00),
        ("#F0A8", 0xFF_00_AA),
        ("#00ff00", 0x00_FF_00),
        ("#0000ff80", 0x00_00_FF),
        ("rgb(0, 128, 255)", 0x00_80_FF),
        ("RGBA(300,-1,0,1)", 0xFF_00_00),
        ("rgb(100% 50% 0% / 50%)", 0xFF_80_00),
        ("lime", 0x00_FF_00),
        ("PeachPuff", 0xFF_DA_B9),
        ("lightgray", 0xD3_D3_D3),
        ("slategrey", 0x70_80_90),
        ("rebeccapurple", 0x66_33_99),
        ("blue !important", 0x00_00_FF),
    ] {
        assert_eq!(
            color(&format!("::cue(c) {{ color: {value} }}")),
            Some(rgb),
            "{value}"
        );
    }
    for value in [
        "#ff",
        "#+fff",
        "#gg0000",
        "rgb(1, 2)",
        "rgb(a, b, c)",
        "nocolor",
        "superlonggreynamenamename",
    ] {
        assert_eq!(
            color(&format!("::cue(c) {{ color: {value} }}")),
            None,
            "{value}"
        );
    }
    // What's behind it keeps its alpha; one see-through, or none, is none.
    assert_eq!(behind("background-color: #00f8"), Some(0x00_00_FF_88));
    assert_eq!(
        behind("background-color: rgba(0, 0, 255, .25)"),
        Some(0x00_00_FF_40)
    );
    assert_eq!(
        behind("background-color: rgb(0 0 255 / 50%)"),
        Some(0x00_00_FF_80)
    );
    assert_eq!(
        behind("background: url(a.png) #00f no-repeat"),
        Some(0x00_00_FF_FF)
    );
    assert_eq!(
        behind("background: rgb(0 0 255) fixed"),
        Some(0x00_00_FF_FF)
    );
    assert_eq!(
        behind("background-color: red; background-color: transparent"),
        None
    );
    assert_eq!(behind("background-color: red; background: none"), None);
    assert_eq!(
        behind("background-color: red; background-color: nope"),
        Some(0xFF_00_00_FF)
    );
}

#[test]
fn weight_slant_and_lines_are_read_as_css_writes_them() {
    assert_eq!(flags("font-weight: bold"), BOLD);
    assert_eq!(flags("font-weight: bolder"), BOLD);
    assert_eq!(flags("font-weight: 600"), BOLD);
    assert_eq!(flags("font-weight: 599"), PLAIN);
    assert_eq!(flags("font-weight: bold; font-weight: lighter"), PLAIN);
    assert_eq!(flags("font-weight: bold; font-weight: heavy"), BOLD);
    assert_eq!(flags("font-style: italic"), [true, false, false, false]);
    assert_eq!(
        flags("font-style: oblique 10deg"),
        [true, false, false, false]
    );
    assert_eq!(flags("font-style: italic; font-style: normal"), PLAIN);
    assert_eq!(
        flags("font-style: italic; font-style: slanted"),
        [true, false, false, false]
    );
    assert_eq!(
        flags("text-decoration: underline"),
        [false, false, true, false]
    );
    assert_eq!(
        flags("text-decoration: underline wavy red line-through"),
        [false, false, true, true]
    );
    assert_eq!(
        flags("text-decoration-line: line-through"),
        [false, false, false, true]
    );
    assert_eq!(
        flags("text-decoration: underline; text-decoration: none"),
        PLAIN
    );
    // Unknown properties, and sizes and fonts, passed over.
    assert_eq!(
        flags("font-size: 2em; FONT-FAMILY: serif; opacity: 0.5"),
        PLAIN
    );
    // Of an element, as of a cue.
    assert_eq!(
        styled("::cue(u) { text-decoration: none }", ("<u>a</u>", None))[0].1,
        PLAIN
    );
}
