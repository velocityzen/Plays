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
