use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::cue::properties::assert_well_formed;

/// Lines of words, some none.
#[hegel::composite]
fn lines(tc: &TestCase) -> Vec<Vec<String>> {
    let word = gs::from_regex(r"[A-Za-z0-9.,!?'\-]{1,8}").fullmatch(true);
    let line = gs::vecs(word).max_size(5);
    tc.draw(gs::vecs(line).min_size(1).max_size(4))
}

/// Words with any spaces and tabs between them and around their lines,
/// broken by any line breaks, read as CSS's `pre-line` has them: a
/// space between them, none around their lines, the lines kept but the
/// blank ones at either end.
#[hegel::test]
fn words_read_back_as_written_their_spaces_run_together(tc: TestCase) {
    let lines = tc.draw(lines());
    tc.assume(lines.iter().any(|words| !words.is_empty()));
    let spaces = |least| tc.draw(gs::from_regex(&format!("[ \t]{{{least},3}}")).fullmatch(true));
    let mut source = String::new();
    for (at, words) in lines.iter().enumerate() {
        // Any break, but a `\n` right after a `\r`, which with it is one.
        if at > 0 {
            let breaks = if source.ends_with('\r') {
                vec!["\r\n", "\r"]
            } else {
                vec!["\n", "\r\n", "\r"]
            };
            source.push_str(tc.draw(gs::sampled_from(breaks)));
        }
        source.push_str(&spaces(0));
        source.push_str(&words.join(&spaces(1)));
        source.push_str(&spaces(0));
    }
    let text = parse(&source, &Sheet::default(), None).unwrap();
    assert_well_formed(&text);
    let read: Vec<String> = lines.iter().map(|words| words.join(" ")).collect();
    let read = read.join("\n");
    assert_eq!(text.text, read.trim_matches('\n'), "{source:?}");
    assert!(text.spans.iter().all(|span| *span
        == Span {
            len: span.len,
            ..Span::default()
        }));
}

/// Each word in a tag or none, after a timestamp or not, and followed by
/// an ampersand, by name or number: `<i>`, `<b>` and `<u>` style what
/// they hold; `<c>`, `<v>` and `<lang>` hold their words alone; a ruby's
/// text is in parentheses after its base; timestamps pass by.
#[hegel::test]
fn tags_style_what_they_hold_and_references_are_their_characters(tc: TestCase) {
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(5));
    let mut source = String::new();
    let mut read = String::new();
    let mut expected = Vec::new();
    for _ in 0..count {
        let word = tc.draw(gs::from_regex(r"[a-z]{1,5}").fullmatch(true));
        let tag = tc.draw(gs::sampled_from(vec![
            "", "i", "b", "u", "c", "c.yellow", "v Bob", "lang en", "ruby",
        ]));
        if tc.draw(gs::booleans()) {
            source.push_str("<00:00:01.500>");
        }
        let ampersand = tc.draw(gs::sampled_from(vec!["&amp;", "&#38;", "&#x26;"]));
        let shown = match tag {
            "" => {
                source.push_str(&format!("{word}{ampersand}"));
                format!("{word}&")
            }
            "ruby" => {
                let over = tc.draw(gs::from_regex(r"[a-z]{1,3}").fullmatch(true));
                source.push_str(&format!("<ruby>{word}<rt>{over}</rt></ruby>{ampersand}"));
                format!("{word}({over})&")
            }
            tag => {
                let name = tag.split(['.', ' ']).next().unwrap();
                source.push_str(&format!("<{tag}>{word}{ampersand}</{name}>"));
                format!("{word}&")
            }
        };
        let look = (tag == "i", tag == "b", tag == "u");
        expected.extend(std::iter::repeat_n(look, shown.len()));
        read.push_str(&shown);
    }
    let text = parse(&source, &Sheet::default(), None).unwrap();
    assert_well_formed(&text);
    assert_eq!(text.text, read, "{source}");
    let mut looks = Vec::new();
    for span in &text.spans {
        looks.extend(std::iter::repeat_n(
            (span.italic, span.bold, span.underline),
            span.len,
        ));
    }
    assert_eq!(looks, expected, "{source}");
}

#[hegel::test]
fn any_payload_is_well_formed_text_or_none(tc: TestCase) {
    let source = tc.draw(gs::text().max_size(80));
    if let Some(text) = parse(&source, &Sheet::default(), None) {
        assert_well_formed(&text);
    }
    let marked = tc.draw(
        gs::from_regex(r"(<(/?[a-z]{0,4}(\.[a-z]{1,3})*( [a-z]{1,3})?|[0-9:.]{0,12})>?|&[a-z#0-9]{0,6};?|[a-z \n]{0,4})*")
            .fullmatch(true),
    );
    if let Some(text) = parse(&marked, &Sheet::default(), None) {
        assert_well_formed(&text);
    }
}
