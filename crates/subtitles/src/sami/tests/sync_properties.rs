use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::ass::parse_ass;
use crate::cue::properties::assert_well_formed;

#[hegel::test]
fn a_classs_paragraphs_show_on_lines_of_their_own(tc: TestCase) {
    let paragraph = hegel::tuples!(
        gs::sampled_from(vec!["ENCC", "KRCC"]),
        gs::from_regex(r"[A-Za-z0-9]{1,6}( [A-Za-z0-9]{1,6}){0,2}").fullmatch(true)
    );
    let paragraphs = tc.draw(gs::vecs(paragraph).min_size(1).max_size(4));
    let source: String = paragraphs
        .iter()
        .map(|(class, words)| format!("<P Class={class}>{words}\n"))
        .collect();
    let mut reader = Reader::default();
    let mut out = String::new();
    let synced = reader.to_ass(&source, Some("encc"), &mut out);
    let ours: Vec<&str> = paragraphs
        .iter()
        .filter(|(class, _)| *class == "ENCC")
        .map(|(_, words)| words.as_str())
        .collect();
    if ours.is_empty() {
        assert_eq!(synced, Synced::Passes);
        assert!(out.is_empty());
        return;
    }
    assert_eq!(synced, Synced::Shows);
    let text = parse_ass(&out).unwrap();
    assert_well_formed(&text);
    assert_eq!(text.text, ours.join("\n"));
}

#[hegel::test]
fn a_paragraph_of_nbsp_clears_what_showed(tc: TestCase) {
    let words = tc.draw(gs::from_regex(r"[a-z ]{0,8}").fullmatch(true));
    let mut out = String::new();
    let source = format!("<P Class=ENCC>{words}<p class=encc> &nbsp;{words}");
    assert_eq!(
        Reader::default().to_ass(&source, None, &mut out),
        Synced::Clears
    );
}

#[hegel::test]
fn any_sync_is_an_ass_line_of_well_formed_text(tc: TestCase) {
    let source = tc.draw(
        gs::from_regex(
            r"(<(P|p|BR|br|b|i|font)( (class|ID|id)=[a-zA-Z]{0,4})?>?|&nbsp;|[a-z \n]{0,4})*",
        )
        .fullmatch(true),
    );
    let class = tc.draw(gs::optional(gs::sampled_from(vec!["a", "B", ""])));
    let mut reader = Reader::default();
    for _ in 0..2 {
        let mut out = String::new();
        let synced = reader.to_ass(&source, class, &mut out);
        if synced != Synced::Shows {
            assert!(out.is_empty());
        }
        if let Some(text) = parse_ass(&out) {
            assert_well_formed(&text);
        }
    }
}
