use hegel::TestCase;
use hegel::generators as gs;

use super::tests::{decoder_of, packet};
use super::*;

/// A track's packets: each its text or any bytes, its time and length.
#[hegel::composite]
fn packets(tc: &TestCase) -> Vec<(Vec<u8>, Option<i64>, i64)> {
    let markup: Vec<Vec<u8>> = [
        "Hello",
        "<i>Hello</b>",
        "{\\an8}Hello",
        "0,0,Default,,0,0,0,,{\\k20}Hel{\\p1}m 0 0 l 9 9{\\p0}lo",
        "<v Ann>Hello <c.red>you",
        "<SYNC Start=1000><P Class=ENCC>Hello<P Class=FRCC>&nbsp;",
        "{0}{25}{y:i}Hello|you",
        "\u{14}\u{2c}",
    ]
    .map(|text| text.as_bytes().to_vec())
    .to_vec();
    let bytes = gs::vecs(gs::integers::<u8>()).max_size(64);
    tc.draw(
        gs::vecs(hegel::tuples!(
            hegel::one_of!(gs::sampled_from(markup), bytes),
            gs::optional(gs::integers::<i64>().min_value(0).max_value(1 << 40)),
            gs::integers::<i64>().min_value(0).max_value(1 << 40)
        ))
        .max_size(6),
    )
}

#[hegel::test]
fn whatever_a_packet_holds_what_it_shows_ends_after_it_starts(tc: TestCase) {
    let id = tc.draw(gs::sampled_from(vec![
        codec::Id::SUBRIP,
        codec::Id::ASS,
        codec::Id::WEBVTT,
        codec::Id::SAMI,
        codec::Id::MICRODVD,
        codec::Id::EIA_608,
    ]));
    let given = tc.draw(gs::booleans());
    let at = Timeline {
        time_base: 0.001,
        offset: 1.0,
    };
    let mut decoder = decoder_of(id);
    let mut words = Words::of_track(id, &decoder, None, None).with_durations(given);
    for (text, pts, duration) in tc.draw(packets()) {
        let Some(shown) = words.read(&mut decoder, &packet(&text, pts, duration), at) else {
            continue;
        };
        assert!(shown.start.is_finite());
        if let End::At(end) = shown.end {
            assert!(end > shown.start, "{id:?} {text:?}");
        }
    }
}
