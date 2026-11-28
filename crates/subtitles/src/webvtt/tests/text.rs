use super::*;

/// A run of a cue's text, and whether it's italic, bold and underlined,
/// its colour and what's behind it.
type Run = (String, [bool; 3], Option<u32>, Option<u32>);

fn runs(source: &str) -> Vec<Run> {
    let text = parse(source, &Sheet::default(), None).expect(source);
    let mut at = 0;
    text.spans
        .iter()
        .map(|span| {
            let words = text.text[at..at + span.len].to_owned();
            at += span.len;
            assert!(!span.strikeout && span.look.is_none(), "{source}");
            (
                words,
                [span.italic, span.bold, span.underline],
                span.color,
                span.background,
            )
        })
        .collect()
}

fn words(source: &str) -> String {
    parse(source, &Sheet::default(), None).expect(source).text
}

fn plain(words: &str) -> Run {
    (words.into(), [false; 3], None, None)
}

const YELLOW: u32 = 0xFF_FF_00;
const BLUE: u32 = 0x00_00_FF;
const RED: u32 = 0xFF_00_00;
/// What's behind text, opaque blue and black.
const BEHIND_BLUE: u32 = 0x00_00_FF_FF;
const BEHIND_BLACK: u32 = 0x00_00_00_FF;

#[test]
fn bold_italic_and_underline_are_kept_with_the_default_classes_colours() {
    assert_eq!(
        runs("<b>bold</b> <i>it</i> <u>un</u>"),
        [
            ("bold".into(), [false, true, false], None, None),
            plain(" "),
            ("it".into(), [true, false, false], None, None),
            plain(" "),
            ("un".into(), [false, false, true], None, None),
        ]
    );
    // On any element, a `bg_` one behind the text; others passed over.
    assert_eq!(
        runs("<c.yellow>Y</c><c.bg_blue.red.loud>R</c><b.cyan>C</b><c.loud>L</c>"),
        [
            ("Y".into(), [false; 3], Some(YELLOW), None),
            ("R".into(), [false; 3], Some(RED), Some(BEHIND_BLUE)),
            ("C".into(), [false, true, false], Some(0x00_FF_FF), None),
            plain("L"),
        ]
    );
    // The later in the spec's style sheet, whatever their order; each
    // colour of the eight.
    assert_eq!(runs("<c.blue.red>a</c>")[0].2, Some(BLUE));
    assert_eq!(runs("<c.red.blue>a</c>")[0].2, Some(BLUE));
    assert_eq!(runs("<c.bg_black.bg_white>a</c>")[0].3, Some(BEHIND_BLACK));
    for (class, color) in COLORS {
        assert_eq!(runs(&format!("<c.{class}>a</c>"))[0].2, Some(color));
    }
    // What's in an element looks as it does, but as it's set itself.
    assert_eq!(
        runs("<c.bg_black><i>a <c.yellow>b</c></i></c>"),
        [
            ("a ".into(), [true, false, false], None, Some(BEHIND_BLACK)),
            (
                "b".into(),
                [true, false, false],
                Some(YELLOW),
                Some(BEHIND_BLACK)
            ),
        ]
    );
}

#[test]
fn an_end_tag_closes_the_innermost_alone_if_its_named_so() {
    assert_eq!(
        runs("<b>a<i>b</b>c</i>d</b>e"),
        [
            ("a".into(), [false, true, false], None, None),
            ("bc".into(), [true, true, false], None, None),
            ("d".into(), [false, true, false], None, None),
            plain("e"),
        ]
    );
    // Nor one of a name the spec doesn't know, which opens none.
    assert_eq!(runs("<i>a<x>b</x>c</i>d")[0].0, "abc");
    assert_eq!(runs("<i >a</i >b")[0].0, "ab");
    // Past 16 deep, an element isn't opened.
    let deep = "<c>".repeat(16);
    assert_eq!(runs(&format!("{deep}<b>a</b>")), [plain("a")]);
    let deep = "<c>".repeat(15);
    assert_eq!(runs(&format!("{deep}<b>a</b>"))[0].1, [false, true, false]);
}

#[test]
fn a_rubys_text_follows_its_base_in_parentheses() {
    assert_eq!(words("<ruby>漢字<rt>かんじ</rt></ruby>"), "漢字(かんじ)");
    assert_eq!(
        words("<ruby>漢<rt>kan</rt>字<rt>ji</rt></ruby>!"),
        "漢(kan)字(ji)!"
    );
    // Closed with its ruby, or at the end; outside one, no ruby text.
    assert_eq!(words("<ruby>a<rt>b</ruby>c<rt>d</rt>"), "a(b)cd");
    assert_eq!(words("<ruby>a<rt>b"), "a(b)");
    assert_eq!(words("<rt>a</rt>b"), "ab");
    assert_eq!(words("<ruby><i>a<rt>b</rt></i></ruby>"), "ab");
    // Styled as the ruby's text is.
    assert_eq!(
        runs("<ruby>a<rt.red>b</rt></ruby>"),
        [plain("a"), ("(b)".into(), [false; 3], Some(RED), None)]
    );
}

#[test]
fn voices_languages_timestamps_and_tags_cut_short_leave_their_words() {
    assert_eq!(
        runs("<v.loud Esme Bell>Hi</v> <lang en-GB>there</lang><00:00:01.000> you<b"),
        [plain("Hi there you")]
    );
    assert_eq!(words("a<"), "a");
    // Classes before an annotation.
    assert_eq!(runs("<v.yellow Esme>a</v>")[0].2, Some(YELLOW));
}

#[test]
fn references_are_read_and_spaces_run_together_as_css_pre_line_has_them() {
    assert_eq!(
        words("a &amp; b &lt;i&gt; &lrm;x&nbsp;y&rlm; &#x41;&#66; &bogus; & c"),
        "a & b <i> \u{200E}x\u{A0}y\u{200F} AB &bogus; & c"
    );
    // A tag the reference makes isn't one.
    assert_eq!(runs("&lt;b>a"), [plain("<b>a")]);
    assert_eq!(words("a  \t b\0c"), "a bc");
    assert_eq!(words("\n a <b> </b> \r\n b \rc\n"), "a\nb\nc");
    assert_eq!(words("a\n\nb"), "a\n\nb");
    assert_eq!(parse(" <b> </b>\t", &Sheet::default(), None), None);
    assert_eq!(parse("", &Sheet::default(), None), None);
}
