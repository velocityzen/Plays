use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::testing::mp4_box;

/// A cue's identifier, settings and payload, each where it has one.
type Written = (Option<String>, Option<String>, String);

#[hegel::test]
fn a_samples_cues_read_back_as_written(tc: TestCase) {
    let part = || gs::text().max_size(20);
    let cue = hegel::tuples!(gs::optional(part()), gs::optional(part()), part());
    let cues_written: Vec<Written> = tc.draw(gs::vecs(cue).max_size(4));
    let sample: Vec<u8> = cues_written
        .iter()
        .flat_map(|(identifier, settings, payload)| {
            let parts = [
                identifier
                    .as_ref()
                    .map(|id| mp4_box(b"iden", id.as_bytes())),
                settings
                    .as_ref()
                    .map(|settings| mp4_box(b"sttg", settings.as_bytes())),
                Some(mp4_box(b"payl", payload.as_bytes())),
            ];
            mp4_box(
                b"vttc",
                &parts.into_iter().flatten().flatten().collect::<Vec<_>>(),
            )
        })
        .collect();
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
                parts.payload.into_owned(),
            )
        })
        .collect();
    assert_eq!(read, cues_written);
}

#[hegel::test]
fn any_bytes_are_cues_and_a_header(tc: TestCase) {
    let bytes = tc.draw(gs::binary().max_size(100));
    assert!(cues(&bytes).count() <= bytes.len() / 16);
    let _ = header(&bytes);
}
