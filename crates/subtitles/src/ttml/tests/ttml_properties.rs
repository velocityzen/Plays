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

/// A piece of a document's body that shows much at once: a paragraph of
/// words each shown from a time of its own, a long paragraph showing
/// throughout as short ones come and go, or paragraphs overlapping, each
/// from a time of its own; of a few or thousands, in seconds.
#[hegel::composite]
fn crowded(tc: &TestCase) -> String {
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(3000));
    let word = tc.draw(gs::from_regex(r"[a-z]{1,8}").fullmatch(true));
    let apart = tc.draw(gs::integers::<u32>().min_value(1).max_value(5));
    match tc.draw(gs::integers::<u8>().max_value(2)) {
        0 => {
            let spans: String = (0..count)
                .map(|at| format!("<span begin='{}s'>{word}{at} </span>", at as u32 * apart))
                .collect();
            format!(
                "<p begin='0s' end='{}s'>{spans}</p>",
                count as u32 * apart + 1
            )
        }
        1 => {
            let long = word.repeat(tc.draw(gs::integers::<usize>().min_value(1).max_value(4000)));
            let others: String = (0..count)
                .map(|at| {
                    let begin = at as u32 * apart;
                    format!(
                        "<p begin='{begin}s' end='{}s'>{word}{at}</p>",
                        begin + apart
                    )
                })
                .collect();
            format!(
                "<p begin='0s' end='{}s'>{long}</p>{others}",
                count as u32 * apart
            )
        }
        _ => (0..count)
            .map(|at| {
                let begin = at as u32 * apart;
                format!(
                    "<p begin='{begin}s' end='{}s'>{word}{at}</p>",
                    2 * begin + apart
                )
            })
            .collect(),
    }
}

/// However much shows at once, what a document keeps of what it shows is
/// within a multiple of what's read of it, its text and its runs, or a
/// megabyte; and it shows from its first moment as it would.
#[hegel::test(test_cases = 40)]
fn what_a_document_shows_is_kept_in_proportion_to_it(tc: TestCase) {
    let pieces = tc.draw(gs::vecs(crowded()).min_size(1).max_size(3));
    let document = format!(
        "<tt xmlns='http://www.w3.org/ns/ttml'><body>{}</body></tt>",
        pieces.concat()
    );
    let (_, builder) = build(document.as_bytes()).expect("TTML");
    let read = builder.text.len() + builder.runs.len() * size_of::<Span>();
    let shown = Document::read(document.as_bytes()).expect("TTML");
    let kept: usize = shown
        .cues
        .iter()
        .flat_map(|cue| &cue.texts)
        .map(|text| text.text.len() + text.spans.len() * size_of::<Span>())
        .sum();
    // Past the most, a moment more, no bigger than all that's read.
    let most = (KEPT * read).max(KEPT_AT_LEAST) + read;
    assert!(kept <= most, "{kept} kept of {read} read");
    assert_eq!(shown.cues.first().map(|cue| cue.start), Some(0.0));
}
