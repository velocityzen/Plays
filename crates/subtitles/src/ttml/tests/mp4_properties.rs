use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::test]
fn a_samples_cues_are_within_it(tc: TestCase) {
    let times = || gs::integers::<u32>().max_value(20_000);
    let paragraphs = tc.draw(gs::vecs(hegel::tuples!(times(), times())).max_size(4));
    let body: String = paragraphs
        .iter()
        .map(|(begin, length)| format!("<p begin='{begin}ms' dur='{length}ms'>x</p>"))
        .collect();
    let document = format!("<tt xmlns='http://www.w3.org/ns/ttml'><body>{body}</body></tt>");
    let start = tc.draw(gs::floats::<f64>().min_value(0.0).max_value(100.0));
    let end = tc.draw(gs::optional(
        gs::floats::<f64>().min_value(0.0).max_value(100.0),
    ));
    let end = end.map(|length| start + length);
    let tag = tc.draw(gs::sampled_from(vec![TAG, ISMV_TAG]));
    let cues = sample(document.as_bytes(), tag, (start, end)).unwrap();
    for cue in &cues {
        assert!(start <= cue.start);
        let till = cue.end.unwrap_or(f64::INFINITY);
        assert!(cue.start < till);
        assert!(end.is_none_or(|end| till <= end));
    }
    assert_eq!(sample(b"<x/>", tag, (start, end)), None);
}

/// A sample of one paragraph shows it within the sample: from when it
/// starts, on the track's timeline or, ISMV's, from the sample's start,
/// or the sample's start if later, till when it ends or the sample does,
/// whichever is sooner; nothing if that's no time.
#[hegel::test]
fn a_sample_of_one_paragraph_shows_it_within_the_sample(tc: TestCase) {
    let begin = tc.draw(gs::integers::<u32>().max_value(20_000));
    let length = tc.draw(gs::integers::<u32>().max_value(20_000));
    let document = format!(
        "<tt xmlns='http://www.w3.org/ns/ttml'><body><p begin='{begin}ms' dur='{length}ms'>x</p></body></tt>"
    );
    let start = tc.draw(gs::floats::<f64>().min_value(0.0).max_value(100.0));
    let end = tc.draw(gs::optional(
        gs::floats::<f64>().min_value(0.0).max_value(100.0),
    ));
    let end = end.map(|length| start + length);
    let tag = tc.draw(gs::sampled_from(vec![TAG, ISMV_TAG]));
    let cues = sample(document.as_bytes(), tag, (start, end)).unwrap();
    let offset = if tag == ISMV_TAG { start } else { 0.0 };
    // It ends where it would if it said its end.
    let from = f64::from(begin) / 1000.0;
    let till = f64::from(begin + length) / 1000.0;
    let (from, till) = (
        (from + offset).max(start),
        (till + offset).min(end.unwrap_or(f64::INFINITY)),
    );
    let shown: Vec<(f64, Option<f64>)> = cues.iter().map(|cue| (cue.start, cue.end)).collect();
    if length == 0 || from >= till {
        assert_eq!(shown, []);
    } else {
        assert_eq!(shown, [(from, Some(till))]);
        assert_eq!(cues[0].texts[0].text, "x");
    }
}
