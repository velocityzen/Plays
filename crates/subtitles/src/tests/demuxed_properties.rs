use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::cue::properties::assert_well_formed;
use crate::testing::{mov_text_entry, mov_text_sample, mp4_box};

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

/// A packet as `stream` writes one, of `words`: random bytes almost never
/// are.
fn packet(stream: &Demuxed, words: &str) -> Vec<u8> {
    match stream {
        Demuxed::Mp4Webvtt(_) => mp4_box(b"vttc", &mp4_box(b"payl", words.as_bytes())),
        Demuxed::MatroskaWebvtt(_) => words.as_bytes().to_vec(),
        Demuxed::Ttml(_) => format!(
            "<tt xmlns='http://www.w3.org/ns/ttml'><body><div><p>{words}</p></div></body></tt>"
        )
        .into_bytes(),
        Demuxed::MovText(_) => mov_text_sample(words, &[]),
    }
}

#[hegel::test]
fn any_packet_shows_well_formed_cues_in_order_within_it(tc: TestCase) {
    let stream = tc.draw(gs::sampled_from(streams()));
    // Any bytes, or a packet of words as the stream writes one.
    let words = tc.draw(gs::optional(
        gs::from_regex(r"[a-z]{1,8}( [a-z]{1,8}){0,2}").fullmatch(true),
    ));
    let data = match &words {
        Some(words) => packet(&stream, words),
        None => tc.draw(gs::binary().max_size(120)),
    };
    let addition = tc.draw(gs::optional(gs::binary().max_size(20)));
    let start = tc.draw(gs::floats::<f64>().min_value(0.0).max_value(1000.0));
    let end = tc.draw(gs::optional(
        gs::floats::<f64>().min_value(0.0).max_value(100.0),
    ));
    let end = end.map(|length| start + length);
    let tick = tc.draw(gs::floats::<f64>().min_value(1e-6).max_value(1.0));
    let mut last = start;
    let mut calls = 0;
    stream.cues(
        &data,
        addition.as_deref(),
        (start, end),
        tick,
        |from, till, texts| {
            calls += 1;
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
    // A packet of words shows them once, but TTML's for no time, which
    // shows nothing.
    if words.is_some() {
        let none = matches!(stream, Demuxed::Ttml(_)) && end == Some(start);
        assert_eq!(calls, usize::from(!none), "{stream:?}");
    }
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
    // Any bytes, maybe after the word a WebVTT header starts with.
    let header: &[u8] = tc.draw(gs::sampled_from(vec![&b""[..], b"WEBVTT", b"WEBVTT\n"]));
    let extradata = [header, &tc.draw(gs::binary().max_size(40))].concat();
    let Some(demuxed) = Demuxed::of(codec, tag, &extradata) else {
        let webvtt =
            codec == "none" && (tag == webvtt::mp4::TAG || webvtt::matroska::is_header(&extradata));
        let ttml = codec == "ttml" && (tag == ttml::mp4::TAG || tag == ttml::mp4::ISMV_TAG);
        let mov_text = codec == "mov_text" && tag == mov_text::TAG;
        assert!(!webvtt && !ttml && !mov_text);
        return;
    };
    // An MP4 tag says the stream's form before a header does.
    let webvtt = codec == "none" && tag == webvtt::mp4::TAG;
    let matroska = codec == "none" && !webvtt && webvtt::matroska::is_header(&extradata);
    match demuxed {
        Demuxed::Mp4Webvtt(_) => assert!(webvtt),
        Demuxed::MatroskaWebvtt(_) => assert!(matroska),
        Demuxed::Ttml(tagged) => {
            assert_eq!(codec, "ttml");
            assert_eq!(tagged, tag);
        }
        Demuxed::MovText(_) => assert!(codec == "mov_text" && tag == mov_text::TAG),
    }
}
