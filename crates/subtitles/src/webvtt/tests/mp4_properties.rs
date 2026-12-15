use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::testing::mp4_box;

/// A cue's identifier, settings and payload, each where it has one.
type Written = (Option<String>, Option<String>, Option<String>);

/// Each cue of a sample with its parts in any order, and those with a
/// payload read back as written; one without is none.
#[hegel::test]
fn a_samples_cues_read_back_as_written(tc: TestCase) {
    let part = || gs::optional(gs::text().max_size(20));
    let cue = hegel::tuples!(part(), part(), part());
    let cues_written: Vec<Written> = tc.draw(gs::vecs(cue).max_size(4));
    let mut sample = Vec::new();
    for (identifier, settings, payload) in &cues_written {
        let parts = [
            identifier
                .as_ref()
                .map(|id| mp4_box(b"iden", id.as_bytes())),
            settings
                .as_ref()
                .map(|settings| mp4_box(b"sttg", settings.as_bytes())),
            payload
                .as_ref()
                .map(|payload| mp4_box(b"payl", payload.as_bytes())),
        ];
        let parts: Vec<Vec<u8>> = parts.into_iter().flatten().collect();
        let parts = tc.draw(gs::permutations(parts));
        sample.extend(mp4_box(b"vttc", &parts.concat()));
    }
    let sample = if sample.is_empty() {
        mp4_box(b"vtte", &[])
    } else {
        sample
    };
    let read: Vec<Written> = cues(&sample)
        .map(|parts| {
            (
                parts.identifier.map(String::from),
                parts.settings.map(String::from),
                Some(parts.payload.into_owned()),
            )
        })
        .collect();
    let shown: Vec<Written> = cues_written
        .into_iter()
        .filter(|cue| cue.2.is_some())
        .collect();
    assert_eq!(read, shown);
}

#[hegel::test]
fn any_bytes_are_cues_and_a_header(tc: TestCase) {
    let bytes = tc.draw(gs::binary().max_size(100));
    assert!(cues(&bytes).count() <= bytes.len() / 16);
    let _ = header(&bytes);
}
