use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::cue::properties::assert_well_formed;
use crate::testing::mov_text_entry;

/// A stream of each kind read here.
fn streams() -> Vec<Demuxed> {
    let header = b"WEBVTT\n\nREGION\nid:r\n\nSTYLE\n::cue { color: red }\n";
    vec![
        Demuxed::of("none", webvtt::mp4::TAG, &[]).unwrap(),
        Demuxed::of("none", 0, header).unwrap(),
        Demuxed::of("ttml", ttml::mp4::TAG, &[]).unwrap(),
        Demuxed::of("ttml", ttml::mp4::ISMV_TAG, &[]).unwrap(),
        Demuxed::of("mov_text", mov_text::TAG, &mov_text_entry(0x60, [0, 0])).unwrap(),
    ]
}

#[hegel::test]
fn any_packet_shows_well_formed_cues_in_order_within_it(tc: TestCase) {
    let stream = tc.draw(gs::sampled_from(streams()));
    let data = tc.draw(gs::binary().max_size(120));
    let addition = tc.draw(gs::optional(gs::binary().max_size(20)));
    let start = tc.draw(gs::floats::<f64>().min_value(0.0).max_value(1000.0));
    let end = tc.draw(gs::optional(
        gs::floats::<f64>().min_value(0.0).max_value(100.0),
    ));
    let end = end.map(|length| start + length);
    let tick = tc.draw(gs::floats::<f64>().min_value(1e-6).max_value(1.0));
    let mut last = start;
    stream.cues(
        &data,
        addition.as_deref(),
        (start, end),
        tick,
        |from, till, texts| {
            assert!(!texts.is_empty());
            for text in &texts {
                assert_well_formed(text);
            }
            assert!(last <= from, "{from} after {last}");
            last = from;
            if let Some(till) = till {
                assert!(from <= till);
                assert!(end.is_none_or(|end| till <= end));
            }
        },
    );
}

#[hegel::test]
fn a_stream_is_read_here_where_its_codec_and_tag_say(tc: TestCase) {
    let codec = tc.draw(gs::sampled_from(vec![
        "none", "ttml", "mov_text", "subrip", "ass",
    ]));
    let tag = tc.draw(gs::sampled_from(vec![
        webvtt::mp4::TAG,
        ttml::mp4::TAG,
        ttml::mp4::ISMV_TAG,
        mov_text::TAG,
        0,
    ]));
    let extradata = tc.draw(gs::binary().max_size(40));
    let Some(demuxed) = Demuxed::of(codec, tag, &extradata) else {
        let webvtt =
            codec == "none" && (tag == webvtt::mp4::TAG || webvtt::matroska::is_header(&extradata));
        let ttml = codec == "ttml" && (tag == ttml::mp4::TAG || tag == ttml::mp4::ISMV_TAG);
        let mov_text = codec == "mov_text" && tag == mov_text::TAG;
        assert!(!webvtt && !ttml && !mov_text);
        return;
    };
    let named = match demuxed.codec() {
        "webvtt" => "none",
        name => name,
    };
    assert_eq!(named, codec);
}
