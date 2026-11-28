use super::*;

/// A document of `body`.
fn document(body: &str) -> Vec<u8> {
    format!("<tt xmlns='http://www.w3.org/ns/ttml'><body>{body}</body></tt>").into_bytes()
}

/// Each cue's times and its first text.
fn times(cues: &[Shown]) -> Vec<(f64, Option<f64>, &str)> {
    cues.iter()
        .map(|cue| (cue.start, cue.end, cue.texts[0].text.as_str()))
        .collect()
}

#[test]
fn a_samples_document_is_timed_on_the_tracks_timeline_within_it() {
    let document = document(
        "<p begin='1s' end='3s'>a</p><p begin='4s' end='6s'>b</p>\
         <p begin='9s' end='11s'>c</p>",
    );
    let cues = sample(&document, TAG, (2.0, Some(10.0))).unwrap();
    assert_eq!(
        times(&cues),
        [
            (2.0, Some(3.0), "a"),
            (4.0, Some(6.0), "b"),
            (9.0, Some(10.0), "c")
        ]
    );
    // None that ends as it begins, or begins as it ends.
    let cues = sample(&document, TAG, (3.0, Some(4.0))).unwrap();
    assert_eq!(times(&cues), []);
    // One lasting till the media's end.
    let cues = sample(&document, TAG, (5.0, None)).unwrap();
    assert_eq!(
        times(&cues),
        [(5.0, Some(6.0), "b"), (9.0, Some(11.0), "c")]
    );
    let open = self::document("<p begin='1s'>d</p>");
    let cues = sample(&open, TAG, (0.0, None)).unwrap();
    assert_eq!(times(&cues), [(1.0, None, "d")]);
    let cues = sample(&open, TAG, (0.0, Some(5.0))).unwrap();
    assert_eq!(times(&cues), [(1.0, Some(5.0), "d")]);
    // ISMV's, from the sample's start.
    let cues = sample(&document, ISMV_TAG, (100.0, Some(105.0))).unwrap();
    assert_eq!(
        times(&cues),
        [(101.0, Some(103.0), "a"), (104.0, Some(105.0), "b")]
    );
    assert_eq!(sample(b"WEBVTT", TAG, (0.0, None)), None);
    assert_eq!(
        (TAG.to_le_bytes(), ISMV_TAG.to_le_bytes()),
        (*b"stpp", *b"dfxp")
    );
}
