use super::*;
use crate::webvtt::parse;

/// A run of a cue's text, whether it's italic, bold, underlined and
/// struck out, its colour and what's behind it.
type Run = (String, [bool; 4], Option<u32>, Option<u32>);

/// The sheet of a file whose STYLE block is `css`.
fn sheet(css: &str) -> Sheet {
    Sheet::parse(css)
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

/// The size of a cue of `source`, by `css`.
fn sized(css: &str, source: &str) -> f32 {
    parse(source, &sheet(css), None).expect(source).size
}

#[test]
fn sizes_are_read_as_css_writes_them_a_text_as_big_as_its_first_letter() {
    let size = |value: &str| sized(&format!("::cue {{ font-size: {value} }}"), "x");
    for (value, expected) in [
        ("150%", 1.5),
        ("2em", 2.0),
        ("0.5rem", 0.5),
        ("10vh", 2.0),
        ("larger", 1.2),
        ("smaller", 1.0 / 1.2),
        ("xx-small", 0.6),
        ("x-large", 1.5),
        ("medium", 1.0),
        ("120% !important", 1.2),
        ("1e1%", 0.1),
        ("2E0em", 2.0),
        ("5e-1rem", 0.5),
        (".5em", 0.5),
        // Not read: as the cue's own.
        ("12px", 1.0),
        ("0%", 1.0),
        ("-2em", 1.0),
        ("big", 1.0),
        ("em", 1.0),
        ("NaNem", 1.0),
        ("infem", 1.0),
        ("1e39em", 1.0),
        ("2EM", 1.0),
    ] {
        assert!(
            (size(value) - expected).abs() < 1e-6,
            "{value}: {}",
            size(value)
        );
    }
    // Shares of what it's in; its own past that.
    let css = "::cue { font-size: 2em } ::cue(.half) { font-size: 50% } \
               ::cue(.big) { font-size: 3rem } ::cue(.small) { font-size: small } \
               ::cue(.twice) { font-size: 2em } ::cue(.larger) { font-size: larger }";
    assert_eq!(sized(css, "<c.half>x</c> y"), 1.0);
    assert_eq!(sized(css, "<c.half><c.half>x</c></c>"), 0.5);
    assert_eq!(sized(css, "<c.half><c.big>x</c></c>"), 3.0);
    assert_eq!(sized(css, "<c.big><c.half>x</c></c>"), 1.5);
    assert_eq!(sized(css, "  <c.half> </c>y <c.big>z</c>"), 2.0);
    assert_eq!(sized(css, "<c.small>x</c>"), 8.0 / 9.0);
    assert_eq!(sized(css, "<c.twice>x</c>"), 4.0);
    assert!((sized(css, "<c.larger>x</c>") - 2.4).abs() < 1e-6);
    assert_eq!(sized(css, "<c.big>x</c>"), 3.0);
    // Too big or too small to be a size: the cue's own.
    let huge = "::cue { font-size: 1e30em } ::cue(.x) { font-size: 1e30em }";
    assert_eq!(sized(huge, "x"), 1e30);
    assert_eq!(sized(huge, "<c.x>x</c>"), 1.0);
    let tiny = "::cue { font-size: 1e-30em } ::cue(.x) { font-size: 1e-30em }";
    assert_eq!(sized(tiny, "<c.x>x</c>"), 1.0);
    // The last read wins.
    assert_eq!(sized("::cue { font-size: 2em; font-size: big }", "x"), 2.0);
    assert_eq!(sized("::cue { font-size: 2em; font-size: 0% }", "x"), 2.0);
    assert_eq!(
        sized("::cue { font-size: 2em; font-size: 1e39em }", "x"),
        2.0
    );
}

#[test]
fn fonts_are_the_first_family_named_a_generic_one_the_settings() {
    let fonts = |css: &str, source: &str| {
        let text = parse(source, &sheet(css), None).expect(source);
        let mut at = 0;
        let runs: Vec<(String, u8)> = text
            .spans
            .iter()
            .map(|span| {
                let words = text.text[at..at + span.len].to_owned();
                at += span.len;
                (words, span.font)
            })
            .collect();
        let named: Vec<String> = text.fonts.iter().map(|font| font.to_string()).collect();
        (runs, named)
    };
    let css = r#"::cue { font-family: "Times New Roman", serif }
                 ::cue(.mono) { font-family: Courier New , monospace }
                 ::cue(.plain) { font-family: sans-serif, Arial }
                 ::cue(.quoted) { font-family: 'Gill Sans' }
                 ::cue(.empty) { font-family: "" }"#;
    let (runs, named) = fonts(
        css,
        "a <c.mono>b</c> <c.plain>c</c> <c.quoted>d <c.empty>e</c></c>",
    );
    assert_eq!(named, ["Times New Roman", "Courier New", "Gill Sans"]);
    let words: Vec<(&str, u8)> = runs
        .iter()
        .map(|(words, font)| (&words[..], *font))
        .collect();
    assert_eq!(
        words,
        [
            ("a ", 1),
            ("b", 2),
            (" ", 1),
            ("c", 0),
            (" ", 1),
            ("d e", 3)
        ]
    );
    // A sheet names each font once.
    let again = "::cue(.a) { font-family: Mono } ::cue(.b) { font-family: Mono }";
    assert_eq!(sheet(again).fonts, [Arc::from("Mono")]);
    assert_eq!(
        fonts(again, "<c.a>x</c><c.b>y</c>").0,
        [("xy".to_owned(), 1)]
    );
}

#[test]
fn a_selector_before_cue_matches_the_cues_originating_element_as_the_spec_has_it() {
    // One of no name, namespace, attributes, classes or IDs, with neither
    // a parent nor siblings, as web-platform-tests' embedded style
    // selectors have it.
    for (origin, target, matches) in [
        (":not(video)", "::cue", true),
        ("*|*", "::cue(c)", true),
        ("|*", "::cue(c)", true),
        ("*", "::cue(c)", true),
        ("*", "::cue", true),
        (":not(video, .a, #b, [lang], :hover)", "::cue", true),
        (":not(* > *)", "::cue", true),
        (":not(:not(|*))", "::cue", true),
        (r#":not([title=")"])"#, "::cue", true),
        ("video", "::cue", false),
        (":not(|*)", "::cue", false),
        (":not(*)", "::cue", false),
        (":not(:not(video))", "::cue", false),
        ("* ", "::cue(c)", false),
        ("* > *", "::cue(c)", false),
        ("* + *", "::cue(c)", false),
        ("* ~ *", "::cue(c)", false),
        ("html|*", "::cue(c)", false),
        (".a", "::cue", false),
        ("#b", "::cue", false),
        ("[lang]", "::cue", false),
        (":hover", "::cue", false),
        (":lang(en)", "::cue", false),
        // Not read: dropped.
        ("a b|*", "::cue", false),
        ("|", "::cue", false),
        (":not(video", "::cue", false),
        ("*|*.", "::cue", false),
    ] {
        let css = format!(
            "@namespace html url(http://www.w3.org/1999/xhtml);\n{origin}{target} {{ color: red }}"
        );
        let red = (matches).then_some(0xFF_00_00);
        assert_eq!(color(&css), red, "{origin}{target}");
    }
}

#[test]
fn nots_in_each_other_are_read_to_a_depth_and_past_it_drop_only_their_rule() {
    let (red, blue) = (Some(0xFF_00_00), Some(0x00_00_FF));
    let nested = |depth: usize, inner: &str| {
        let (open, close) = (":not(".repeat(depth), ")".repeat(depth));
        color(&format!(
            "::cue(c) {{ color: blue }} {open}{inner}{close}::cue(c) {{ color: red }}"
        ))
    };
    for depth in 0..40 {
        // `*` matches the element, and `video` doesn't: each `:not()` around
        // it turns that round.
        let read = depth <= 16;
        let even = depth % 2 == 0;
        assert_eq!(
            nested(depth, "*"),
            if read && even { red } else { blue },
            "{depth}"
        );
        assert_eq!(
            nested(depth, "video"),
            if read && !even { red } else { blue },
            "{depth}"
        );
    }
    // Far more than a stack has room for.
    assert_eq!(nested(100_000, "*"), blue);
    assert_eq!(nested(100_001, "video"), blue);
}

#[test]
fn an_originating_elements_selector_counts_toward_a_rules_specificity() {
    let (red, blue) = (Some(0xFF_00_00), Some(0x00_00_FF));
    assert_eq!(
        color(":not(#x)::cue(c) { color: red } ::cue(c.a) { color: blue }"),
        red
    );
    assert_eq!(
        color(":not(video)::cue(c) { color: red } ::cue(c) { color: blue }"),
        red
    );
    assert_eq!(
        color("::cue(c) { color: red } *|*::cue(c) { color: blue }"),
        blue
    );
    assert_eq!(
        color(":not(.x, #y)::cue(c) { color: red } ::cue(c.a.b) { color: blue }"),
        red
    );
    for not in ["[title]", ":hover", "video"] {
        let css = format!(":not({not})::cue(c) {{ color: red }} ::cue(c) {{ color: blue }}");
        assert_eq!(color(&css), red, "{css}");
    }
}

#[test]
fn a_rules_selectors_are_apart_at_its_commas_outside_parentheses_brackets_and_quotes() {
    let apart: Vec<_> =
        selectors(r#"::cue(c), :not(.a, .b)::cue,::cue([voice="a,b"]), ::cue(""#).collect();
    assert_eq!(
        apart,
        [
            "::cue(c)",
            " :not(.a, .b)::cue",
            r#"::cue([voice="a,b"])"#,
            r#" ::cue(""#
        ]
    );
    let spoken = |css: &str| styled(css, ("<v a,b>x</v>", None))[0].2;
    assert_eq!(
        spoken(r#"::cue(i), ::cue(v[voice="a,b"]) { color: red }"#),
        Some(0xFF_00_00)
    );
    let slanted = |css: &str| styled(css, ("<i>x</i>", None))[0].2;
    assert_eq!(
        slanted(r#"::cue(v[voice="(("]), ::cue(i) { color: red }"#),
        Some(0xFF_00_00)
    );
}

#[test]
fn letters_of_any_length_are_read_in_values_and_drop_only_the_selectors_they_end() {
    let named = |value: &str| {
        let sheet = sheet(&format!("::cue {{ font-family: {value} }}"));
        sheet
            .fonts
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
    };
    // Each long enough for an `!important`, which would start within a
    // letter.
    for name in [
        "游ゴシック",
        "微软雅黑",
        "ＭＳ Ｐゴシック",
        "맑은 고딕",
        "Géorgie étroite",
    ] {
        assert_eq!(named(name), [name]);
        assert_eq!(named(&format!("{name} !important")), [name]);
        assert_eq!(named(&format!("{name}!IMPORTANT")), [name]);
        assert_eq!(named(&format!("'{name}', sans-serif")), [name]);
    }
    // A value of letters where a colour is due is none, and what's after
    // it is read.
    assert_eq!(
        color("::cue(c) { color: 赤赤赤赤赤; color: red }"),
        Some(0xFF_00_00)
    );
    // Classes and voices in any script.
    let red = Some(0xFF_00_00);
    assert_eq!(
        styled("::cue(.赤) { color: red }", ("<c.赤>x</c>", None))[0].2,
        red
    );
    assert_eq!(
        styled(
            "::cue(v[voice=\"花子\"]) { color: red }",
            ("<v 花子>x</v>", None)
        )[0]
        .2,
        red
    );
    // A letter where a selector goes on as none can: no rule, and the
    // rules around it apply.
    for end in ["é", "游", "😀", " é"] {
        let css =
            format!("::cue(v[voice=A]{end}) {{ color: red }} ::cue(v) {{ background: blue }}");
        let run = &styled(&css, ("<v A>x</v>", None))[0];
        assert_eq!((run.2, run.3), (None, Some(0x00_00_FF_FF)), "{end}");
    }
}
