use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::cue::properties::assert_well_formed;

/// Paragraphs one after another, each its start and end in milliseconds
/// and its words.
#[hegel::composite]
fn paragraphs(tc: &TestCase) -> Vec<(u32, u32, String)> {
    let count = tc.draw(gs::integers::<usize>().max_value(5));
    let mut at = 0;
    (0..count)
        .map(|_| {
            let start = at + tc.draw(gs::integers::<u32>().max_value(5000));
            let end = start + tc.draw(gs::integers::<u32>().min_value(1).max_value(5000));
            at = end;
            let words = tc
                .draw(gs::from_regex(r"[A-Za-z0-9]{1,6}( [A-Za-z0-9]{1,6}){0,3}").fullmatch(true));
            (start, end, words)
        })
        .collect()
}

#[hegel::test]
fn paragraphs_one_after_another_show_as_written(tc: TestCase) {
    let paragraphs = tc.draw(paragraphs());
    let body: String = paragraphs
        .iter()
        .map(|(start, end, words)| format!("<p begin='{start}ms' end='{end}ms'>{words}</p>"))
        .collect();
    let document = format!(
        "<?xml version='1.0'?><tt xmlns='http://www.w3.org/ns/ttml' xml:lang='en'><body><div>{body}</div></body></tt>"
    );
    let read = Document::read(document.as_bytes()).unwrap();
    assert_eq!(read.language.as_deref(), Some("en"));
    let shown: Vec<(f64, Option<f64>, Vec<String>)> = read
        .cues
        .iter()
        .map(|cue| {
            for text in &cue.texts {
                assert_well_formed(text);
            }
            let texts = cue.texts.iter().map(|text| text.text.clone()).collect();
            (cue.start, cue.end, texts)
        })
        .collect();
    // One running on into the next of the same words, one cue.
    let mut expected: Vec<(f64, Option<f64>, Vec<String>)> = Vec::new();
    for (start, end, words) in paragraphs {
        let (start, end) = (f64::from(start) / 1000.0, Some(f64::from(end) / 1000.0));
        match expected.last_mut() {
            Some(last) if last.1 == Some(start) && last.2 == [words.as_str()] => last.1 = end,
            _ => expected.push((start, end, vec![words])),
        }
    }
    assert_eq!(shown, expected);
}

#[hegel::test]
fn any_document_is_cues_in_order_each_shown_a_while(tc: TestCase) {
    let bytes = tc.draw(gs::binary().max_size(200));
    let _ = Document::read(&bytes);
    let _ = Document::language(&bytes);
    let markup = tc.draw(
        gs::from_regex(r"(<(p|span|br|div|body|region|style|set|layout|head|styling)( (begin|end|dur|region|style|tts:color|xml:space)='[0-9a-z.:#]{0,6}')*/?>|</(p|span|div|body)>|[a-z ]{0,4}|&amp;)*")
            .fullmatch(true),
    );
    let document = format!(
        "<tt xmlns='http://www.w3.org/ns/ttml' xmlns:tts='http://www.w3.org/ns/ttml#styling'>{markup}</tt>"
    );
    let Some(read) = Document::read(document.as_bytes()) else {
        panic!("a tt is TTML");
    };
    let mut last = f64::NEG_INFINITY;
    for cue in &read.cues {
        assert!(cue.start >= last, "{document}");
        assert!(cue.end.is_none_or(|end| cue.start < end), "{document}");
        last = cue.start;
        assert!(!cue.texts.is_empty());
        for text in &cue.texts {
            assert_well_formed(text);
        }
    }
}
