use super::*;
use crate::ass::parse_ass;
use crate::text::parse_plain;

fn text(source: &str) -> Text {
    parse_ass(source).expect("words")
}

fn written(texts: &[Text]) -> String {
    let mut out = String::new();
    words(&mut out, texts, false);
    out
}

#[test]
fn writes_cues_numbered_and_timed() {
    let mut out = String::new();
    write_cue(&mut out, 1, (0.2, 1.0), &[text(r"A & <B>\N{\i1}leaning")]);
    write_cue(&mut out, 2, (3661.5, 3662.0), &[text(r"{\an7}late")]);
    write_cue(&mut out, 3, (-1.0, 0.0004), &[text("early")]);
    write_cue(&mut out, 4, (219_600.5, 219_601.0), &[text("days on")]);
    assert_eq!(
        out,
        "1\n00:00:00,200 --> 00:00:01,000\nA & <B>\n<i>leaning</i>\n\n\
         2\n01:01:01,500 --> 01:01:02,000\nlate\n\n\
         3\n00:00:00,000 --> 00:00:00,000\nearly\n\n\
         4\n61:00:00,500 --> 61:00:01,000\ndays on\n\n"
    );
}

#[test]
fn opens_and_closes_a_runs_tags_on_each_line() {
    assert_eq!(
        written(&[text(r"{\b1\i1}both\Nlines{\i0} bold{\b0}{\u1} plain{\i1}")]),
        "<b><i>both</i></b>\n<b><i>lines</i></b><b> bold</b> plain"
    );
    assert_eq!(written(&[text(r"{\b1}bold")]), "<b>bold</b>");
    // A run of both, whatever else changes in it.
    assert_eq!(written(&[text(r"{\i1}one{\u1} run")]), "<i>one run</i>");
}

#[test]
fn writes_each_text_from_a_line_of_its_own_without_blank_lines_or_spaces_at_the_ends() {
    let texts = [
        text(r" one \N\N  \N"),
        parse_plain("two\r\rthree ").expect("words"),
        text(r"{\i1}four\h"),
    ];
    assert_eq!(written(&texts), "one\ntwo\nthree\n<i>four</i>");
    // Blank lines alone, then a line after spaces.
    let mut blank = text("x");
    blank.text = "\n \n".into();
    blank.spans[0].len = 3;
    assert_eq!(written(&[blank, text(r"\h five")]), "five");
    assert_eq!(written(&[]), "");
}
