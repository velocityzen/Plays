use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::cue::properties::assert_well_formed;

/// A paragraph's start and end in milliseconds, whether it says its end
/// or how long it lasts, its words, and the runs of spaces between them.
type Paragraph = (u32, u32, bool, Vec<String>, Vec<String>);

/// Paragraphs one after another, each its start and end in milliseconds,
/// some for no time, whether it says its end or how long it lasts, and
/// its words, each run of spaces, tabs and line breaks between them as
/// written.
#[hegel::composite]
fn paragraphs(tc: &TestCase) -> Vec<Paragraph> {
    let count = tc.draw(gs::integers::<usize>().max_value(5));
    let mut at = 0;
    (0..count)
        .map(|_| {
            let start = at + tc.draw(gs::integers::<u32>().max_value(5000));
            let end = start + tc.draw(gs::integers::<u32>().max_value(5000));
            at = end;
            let lasting = tc.draw(gs::booleans());
            let words = tc.draw(
                gs::vecs(gs::from_regex(r"[A-Za-z0-9]{1,6}").fullmatch(true))
                    .min_size(1)
                    .max_size(4),
            );
            let spaces = (1..words.len())
                .map(|_| tc.draw(gs::from_regex(r"[ \t\n]{1,3}").fullmatch(true)))
                .collect();
            (start, end, lasting, words, spaces)
        })
        .collect()
}

#[hegel::test]
fn paragraphs_one_after_another_show_as_written(tc: TestCase) {
    let paragraphs = tc.draw(paragraphs());
    let body: String = paragraphs
        .iter()
        .map(|(start, end, lasting, words, spaces)| {
            let till = if *lasting {
                format!("dur='{}ms'", end - start)
            } else {
                format!("end='{end}ms'")
            };
            let mut text = words[0].clone();
            for (space, word) in spaces.iter().zip(&words[1..]) {
                text.push_str(space);
                text.push_str(word);
            }
            format!("<p begin='{start}ms' {till}>{text}</p>")
        })
        .collect();
    // Its language, spaced or not, or none.
    let language = tc.draw(gs::optional(
        gs::from_regex(r"[ \t]{0,2}([a-z]{2}(-[A-Z]{2})?)?[ \t]{0,2}").fullmatch(true),
    ));
    let lang = language
        .as_ref()
        .map_or(String::new(), |language| format!(" xml:lang='{language}'"));
    let document = format!(
        "<?xml version='1.0'?><tt xmlns='http://www.w3.org/ns/ttml'{lang}><body><div>{body}</div></body></tt>"
    );
    let read = Document::read(document.as_bytes()).unwrap();
    let language = language
        .map(|language| language.trim().to_owned())
        .filter(|language| !language.is_empty());
    assert_eq!(read.language, language);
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
    // Each showing for some time, its words a space apart; one running on
    // into the next of the same words, one cue.
    let mut expected: Vec<(f64, Option<f64>, Vec<String>)> = Vec::new();
    for (start, end, lasting, words, _) in paragraphs {
        if start == end {
            continue;
        }
        let words = words.join(" ");
        // One that says how long it lasts ends that long after it starts,
        // in seconds.
        let end = if lasting {
            f64::from(start) / 1000.0 + f64::from(end - start) / 1000.0
        } else {
            f64::from(end) / 1000.0
        };
        let (start, end) = (f64::from(start) / 1000.0, Some(end));
        match expected.last_mut() {
            Some(last) if last.1 == Some(start) && last.2 == [words.as_str()] => last.1 = end,
            _ => expected.push((start, end, vec![words])),
        }
    }
    assert_eq!(shown, expected);
}

#[hegel::test]
fn any_document_is_cues_in_order_each_shown_a_while(tc: TestCase) {
    // Any bytes are TTML or not, its language read alone as read with it.
    let bytes = tc.draw(gs::binary().max_size(200));
    assert_eq!(
        Document::language(&bytes),
        Document::read(&bytes).map(|document| document.language)
    );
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
    // One after another: each from when the one before ends or later.
    let mut last = f64::NEG_INFINITY;
    for cue in &read.cues {
        assert!(cue.start >= last, "{document}");
        assert!(cue.end.is_none_or(|end| cue.start < end), "{document}");
        last = cue.end.unwrap_or(f64::INFINITY);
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
    // A moment that would take it past the most isn't kept.
    let most = (KEPT * read).max(KEPT_AT_LEAST);
    assert!(kept <= most, "{kept} kept of {read} read");
    assert_eq!(shown.cues.first().map(|cue| cue.start), Some(0.0));
}
