use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::ass::parse_ass;
use crate::cue::properties::assert_well_formed;

/// A paragraph: the class it names, quoted or not, whether it says who
/// speaks, and its words, each run of spaces and line breaks between
/// them, before them and after them.
#[derive(Debug)]
struct Paragraph {
    class: usize,
    quoted: bool,
    source: bool,
    words: Vec<(String, String)>,
    before: String,
    after: String,
}

#[hegel::composite]
fn paragraph(tc: &TestCase, classes: usize) -> Paragraph {
    let space = |least| gs::from_regex(&format!("[ \n]{{{least},3}}")).fullmatch(true);
    let word = hegel::tuples!(
        gs::from_regex(r"[A-Za-z0-9]{1,6}").fullmatch(true),
        space(1)
    );
    Paragraph {
        class: tc.draw(gs::integers::<usize>().max_value(classes - 1)),
        quoted: tc.draw(gs::booleans()),
        source: tc.draw(gs::integers::<u8>().max_value(3)) == 0,
        words: tc.draw(gs::vecs(word).min_size(1).max_size(3)),
        before: tc.draw(space(0)),
        after: tc.draw(space(0)),
    }
}

/// `name` with each letter in either case.
#[hegel::composite]
fn any_case(tc: &TestCase, name: String) -> String {
    name.chars()
        .map(|c| {
            if tc.draw(gs::booleans()) {
                c.to_ascii_uppercase()
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect()
}

#[hegel::test]
fn a_classs_paragraphs_show_on_lines_of_their_own_who_speaks_first(tc: TestCase) {
    let classes = tc.draw(
        gs::vecs(gs::from_regex(r"[A-Za-z]{1,5}").fullmatch(true))
            .min_size(1)
            .max_size(3),
    );
    let paragraphs = tc.draw(gs::vecs(paragraph(classes.len())).min_size(1).max_size(4));
    let asked = match tc.draw(gs::integers::<u8>().max_value(2)) {
        0 => None,
        1 => {
            let at = tc.draw(gs::integers::<usize>().max_value(classes.len() - 1));
            Some(tc.draw(any_case(classes[at].clone())))
        }
        _ => Some(tc.draw(gs::from_regex(r"[A-Za-z]{1,5}").fullmatch(true))),
    };
    let source: String = paragraphs
        .iter()
        .map(|paragraph| {
            let class = &classes[paragraph.class];
            let class = if paragraph.quoted {
                format!("\"{class}\"")
            } else {
                class.clone()
            };
            let id = if paragraph.source { " ID=Source" } else { "" };
            let words: String = paragraph
                .words
                .iter()
                .map(|(word, space)| format!("{word}{space}"))
                .collect();
            let words = words.trim_end();
            format!(
                "<P Class={class}{id}>{}{words}{}",
                paragraph.before, paragraph.after
            )
        })
        .collect();
    let ours: Vec<&Paragraph> = paragraphs
        .iter()
        .filter(|paragraph| {
            asked
                .as_ref()
                .is_none_or(|asked| classes[paragraph.class].eq_ignore_ascii_case(asked))
        })
        .collect();
    let mut reader = Reader::default();
    let mut out = String::new();
    let synced = reader.to_ass(&source, asked.as_deref(), &mut out);
    if ours.is_empty() {
        assert_eq!(synced, Synced::Passes);
        assert!(out.is_empty());
        return;
    }
    // Each paragraph's words, one space between them, and one after them
    // if it ends in spaces, but not at the end of what's written, as
    // SubRip's markup drops spaces before the end; who speaks first, on a
    // line of its own if others follow.
    let line = |paragraph: &Paragraph| {
        let words: Vec<&str> = paragraph
            .words
            .iter()
            .map(|(word, _)| word.as_str())
            .collect();
        let after = if paragraph.after.is_empty() { "" } else { " " };
        format!("{}{after}", words.join(" "))
    };
    let lines: Vec<String> = ours
        .iter()
        .filter(|paragraph| !paragraph.source)
        .map(|paragraph| line(paragraph))
        .collect();
    let mut expected = String::new();
    if let Some(speaker) = ours.iter().rev().find(|paragraph| paragraph.source) {
        let break_after = if lines.is_empty() { "" } else { r"\N" };
        expected = format!(r"{{\i1}}{}{{\i0}}{break_after}", line(speaker).trim_end());
    }
    expected.push_str(lines.join(r"\N").trim_end());
    assert_eq!(synced, Synced::Shows);
    assert_eq!(out, expected, "{source}");
    let text = parse_ass(&out).unwrap();
    assert_well_formed(&text);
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
            r"(<(P|p|BR|br|b|i|font)( (class|ID|id)=([a-zA-Z]{0,4}|[Ss]ource))?>?|&nbsp;|[a-z \n]{0,4})*",
        )
        .fullmatch(true),
    );
    let class = tc.draw(gs::optional(gs::sampled_from(vec!["a", "B", ""])));
    // Read again, by the same reader, it's read the same.
    let mut reader = Reader::default();
    let mut read = || {
        let mut out = String::new();
        let synced = reader.to_ass(&source, class, &mut out);
        (synced, out)
    };
    let first = read();
    assert_eq!(read(), first);
    let (synced, out) = first;
    if synced != Synced::Shows {
        assert!(out.is_empty());
    }
    if let Some(text) = parse_ass(&out) {
        assert_well_formed(&text);
    }
}
