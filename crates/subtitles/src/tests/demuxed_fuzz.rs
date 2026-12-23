use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::cue::properties::assert_well_formed;
use crate::testing::{broken_bytes, mov_text_entry, mov_text_sample, mp4_box};

/// A header as the track of a WebVTT file has it.
const HEADER: &[u8] = b"WEBVTT\n\nREGION\nid:r\nlines:2\n\nSTYLE\n::cue(b) { color: red }\n";

/// Timed text sung, blinking, linked, styled, highlighted, in a box of its
/// own and scrolled.
fn timed_text() -> Vec<u8> {
    let events = [
        &[0, 0, 0, 10, 0, 3][..],
        &[0, 0, 1, 0, 0, 0, 0, 2],
        &[0, 0, 2, 0, 0, 2, 0, 4],
        &[0, 0, 3, 0, 0, 4, 0, 9],
    ];
    let boxes = [
        (
            b"styl",
            [&[0, 1][..], &[0, 0, 0, 3, 0, 1, 7, 36, 1, 2, 3, 255]].concat(),
        ),
        (b"hlit", vec![0, 1, 0, 4]),
        (b"hclr", vec![9, 8, 7, 255]),
        (b"krok", events.concat()),
        (b"href", [&[0, 4, 0, 6, 1][..], b"a\0"].concat()),
        (b"blnk", vec![0, 5, 0, 8]),
        (b"tbox", vec![0, 1, 0, 2, 0, 90, 1, 0]),
        (b"dlay", vec![0, 0, 0, 50]),
    ];
    mov_text_sample("Go on, sing", &boxes)
}

/// An MP4 sample of a WebVTT cue.
fn cue() -> Vec<u8> {
    let parts = [
        mp4_box(b"iden", b"one"),
        mp4_box(b"sttg", b"region:r align:end"),
        mp4_box(b"payl", b"<v Ann>Hi &amp; <b>bye</b></v>"),
    ];
    mp4_box(b"vttc", &parts.concat())
}

/// A broken packet of a stream whose header is broken shows well-formed
/// text in order, while it lasts.
#[hegel::test]
fn a_broken_packet_shows_whole_text_or_none(tc: TestCase) {
    const TTML: &[u8] =
        b"<tt xmlns='http://www.w3.org/ns/ttml'><body><p begin='1s' end='2s'>x</p></body></tt>";
    // Each stream's codec and tag, header, packet and what's beside it.
    let streams = [
        (
            ("none", webvtt::mp4::TAG),
            mp4_box(b"vttC", HEADER),
            cue(),
            None,
        ),
        (
            ("none", 0),
            HEADER.to_vec(),
            b"<i>Hi</i>".to_vec(),
            Some(&b"region:r\none"[..]),
        ),
        (("ttml", ttml::mp4::TAG), Vec::new(), TTML.to_vec(), None),
        (
            ("mov_text", mov_text::TAG),
            mov_text_entry(0x1860, [0, -1]),
            timed_text(),
            None,
        ),
    ];
    let ((codec, tag), header, packet, addition) = &tc.draw(gs::sampled_from(streams.to_vec()));
    let header = if tc.draw(gs::booleans()) {
        broken_bytes(&tc, header)
    } else {
        header.clone()
    };
    let Some(stream) = Demuxed::of(codec, *tag, &header) else {
        return;
    };
    let packet = broken_bytes(&tc, packet);
    let addition = addition.map(|addition| broken_bytes(&tc, addition));
    let end = tc.draw(gs::optional(gs::sampled_from(vec![0.5, 1.0, 2.5, 60.0])));
    let mut last = 0.5;
    stream.cues(
        &packet,
        addition.as_deref(),
        (0.5, end),
        0.001,
        |from, till, texts| {
            assert!(!texts.is_empty());
            texts.iter().for_each(assert_well_formed);
            assert!(last <= from, "{from} after {last}");
            last = from;
            if let Some(till) = till {
                assert!(from <= till && end.is_none_or(|end| till <= end));
            }
        },
    );
}
