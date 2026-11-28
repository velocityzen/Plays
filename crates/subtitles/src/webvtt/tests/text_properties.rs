use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::cue::properties::assert_well_formed;

/// Lines of words, any spaces between them.
#[hegel::composite]
fn lines(tc: &TestCase) -> Vec<Vec<String>> {
    let word = gs::from_regex(r"[A-Za-z0-9.,!?'\-]{1,8}").fullmatch(true);
    let line = gs::vecs(word).min_size(1).max_size(5);
    tc.draw(gs::vecs(line).min_size(1).max_size(4))
}

#[hegel::test]
fn words_read_back_as_written_their_spaces_run_together(tc: TestCase) {
    let lines = tc.draw(lines());
    let spaces = || tc.draw(gs::from_regex(r"[ \t]{1,3}").fullmatch(true));
    let written: Vec<String> = lines.iter().map(|words| words.join(&spaces())).collect();
    let source = written.join("\n");
    let text = parse(&source, &Sheet::default(), None).unwrap();
    assert_well_formed(&text);
    let read: Vec<String> = lines.iter().map(|words| words.join(" ")).collect();
    assert_eq!(text.text, read.join("\n"));
    assert!(text.spans.iter().all(|span| *span
        == Span {
            len: span.len,
            ..Span::default()
        }));
}

#[hegel::test]
fn tags_style_what_they_hold_and_references_are_their_characters(tc: TestCase) {
    let words = tc.draw(
        gs::vecs(gs::from_regex(r"[a-z]{1,5}").fullmatch(true))
            .min_size(1)
            .max_size(5),
    );
    let tags = tc.draw(
        gs::vecs(gs::sampled_from(vec!["", "i", "b", "u"]))
            .min_size(words.len())
            .max_size(words.len()),
    );
    let source: String = words
        .iter()
        .zip(&tags)
        .map(|(word, tag)| match *tag {
            "" => format!("{word}&amp;"),
            tag => format!("<{tag}>{word}&amp;</{tag}>"),
        })
        .collect();
    let text = parse(&source, &Sheet::default(), None).unwrap();
    assert_well_formed(&text);
    let read: String = words.iter().map(|word| format!("{word}&")).collect();
    assert_eq!(text.text, read);
    let mut at = 0;
    let mut looks = Vec::new();
    for span in &text.spans {
        looks.extend(std::iter::repeat_n(
            (span.italic, span.bold, span.underline),
            span.len,
        ));
        at += span.len;
    }
    assert_eq!(at, text.text.len());
    let mut expected = Vec::new();
    for (word, tag) in words.iter().zip(&tags) {
        let look = (*tag == "i", *tag == "b", *tag == "u");
        expected.extend(std::iter::repeat_n(look, word.len() + 1));
    }
    assert_eq!(looks, expected);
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
