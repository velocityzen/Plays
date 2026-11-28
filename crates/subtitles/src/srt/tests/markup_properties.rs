use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::ass::parse_ass;
use crate::cue::properties::assert_well_formed;

/// Each character's bold, italic, underline and strikeout.
fn faces(source: &str) -> Vec<(char, [bool; 4])> {
    let mut out = String::new();
    markup(source, &mut out);
    let text = parse_ass(&out).unwrap();
    let mut faces = Vec::new();
    let mut at = 0;
    for span in &text.spans {
        let words = &text.text[at..at + span.len];
        at += span.len;
        let face = [span.bold, span.italic, span.underline, span.strikeout];
        faces.extend(words.chars().map(|c| (c, face)));
    }
    faces
}

#[hegel::test]
fn words_read_back_as_written_their_lines_trimmed(tc: TestCase) {
    let word = gs::from_regex(r"[A-Za-z0-9.,!?'\-]{1,8}").fullmatch(true);
    let line = gs::vecs(word).min_size(1).max_size(4);
    let lines = tc.draw(gs::vecs(line).min_size(1).max_size(3));
    let spaces = || tc.draw(gs::from_regex(r" {0,2}").fullmatch(true));
    let source: Vec<String> = lines
        .iter()
        .map(|words| format!("{}{}{}", spaces(), words.join(" "), spaces()))
        .collect();
    let break_ = tc.draw(gs::sampled_from(vec!["\n", "\r\n", "<br>", "<BR/>"]));
    let mut out = String::new();
    markup(&source.join(break_), &mut out);
    let text = parse_ass(&out).unwrap();
    assert_well_formed(&text);
    let read: Vec<String> = lines.iter().map(|words| words.join(" ")).collect();
    assert_eq!(text.text, read.join("\n"));
}

#[hegel::test]
fn style_tags_set_their_style_on_what_follows_till_they_close(tc: TestCase) {
    let runs = tc.draw(
        gs::vecs(hegel::tuples!(
            gs::from_regex(r"[a-z]{1,4}").fullmatch(true),
            gs::arrays::<_, bool, 4>(gs::booleans())
        ))
        .min_size(1)
        .max_size(5),
    );
    let source: String = runs
        .iter()
        .map(|(word, face)| {
            let tags: Vec<char> = "bius"
                .chars()
                .zip(face)
                .filter(|(_, on)| **on)
                .map(|(tag, _)| tag)
                .collect();
            let open: String = tags.iter().map(|tag| format!("<{tag}>")).collect();
            let close: String = tags.iter().rev().map(|tag| format!("</{tag}>")).collect();
            format!("{open}{word}{close}")
        })
        .collect();
    let expected: Vec<(char, [bool; 4])> = runs
        .iter()
        .flat_map(|(word, [b, i, u, s])| word.chars().map(move |c| (c, [*b, *i, *u, *s])))
        .collect();
    assert_eq!(faces(&source), expected, "{source}");
}

#[hegel::test]
fn any_markup_is_an_ass_line_of_well_formed_text(tc: TestCase) {
    let source = tc.draw(
        gs::from_regex(r#"(</?(b|i|u|s|font|br|x)( (color|size|face)=("[a-z0-9#]{0,7}"|[a-z0-9#]{0,7}))*/?>?|\{[\\a-z0-9:&H]{0,6}\}?|&[a-z#0-9]{0,5};?|[a-z \n<>]{0,4})*"#)
            .fullmatch(true),
    );
    let at = tc.draw(gs::optional(gs::arrays::<_, i32, 4>(gs::integers::<i32>())));
    let mut out = String::new();
    to_ass(&source, at, &mut out);
    if let Some(text) = parse_ass(&out) {
        assert_well_formed(&text);
    }
    let any = tc.draw(gs::text().max_size(40));
    out.clear();
    to_ass(&any, at, &mut out);
    if let Some(text) = parse_ass(&out) {
        assert_well_formed(&text);
    }
}
