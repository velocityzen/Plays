//! A packet FFmpeg demuxes but can't decode, or not all of, read into
//! cues, as the player reads a track's as it plays.

use divan::{AllocProfiler, Bencher, black_box};
use subtitles::demuxed::Demuxed;
use subtitles::webvtt::mp4;
use subtitles::{mov_text, ttml};

#[global_allocator]
static ALLOC: AllocProfiler = AllocProfiler::system();

fn main() {
    divan::main();
}

/// An MP4 box of `kind` holding `content`.
fn boxed(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let size = u32::try_from(content.len() + 8).expect("a small box");
    [&size.to_be_bytes()[..], kind, content].concat()
}

/// The cues `demuxed` reads from a packet of `data`, and `addition`.
fn read(demuxed: &Demuxed, data: &[u8], addition: Option<&[u8]>) -> usize {
    let mut count = 0;
    demuxed.cues(data, addition, (1.0, Some(3.0)), 0.001, |_, _, texts| {
        count += black_box(texts).len();
    });
    count
}

#[divan::bench]
fn mp4_sample(bencher: Bencher) {
    let demuxed = Demuxed::of("none", mp4::TAG, b"").expect("WebVTT in MP4");
    let cue = |settings: &[u8], payload: &[u8]| {
        boxed(
            b"vttc",
            &[boxed(b"sttg", settings), boxed(b"payl", payload)].concat(),
        )
    };
    let sample = [
        cue(b"line:0", b"Where are you going,"),
        cue(b"line:-1", b"<i>so late</i> at night?"),
    ]
    .concat();
    bencher.bench_local(|| read(&demuxed, black_box(&sample), None));
}

#[divan::bench]
fn matroska_block(bencher: Bencher) {
    let demuxed = Demuxed::of("none", 0, b"WEBVTT\n").expect("WebVTT in Matroska");
    let payload = b"Where are you going,\n<i>so late</i> at night?";
    let addition = b"line:0\nfirst";
    bencher.bench_local(|| read(&demuxed, black_box(payload), Some(addition)));
}

#[divan::bench]
fn ttml_sample(bencher: Bencher) {
    let demuxed = Demuxed::of("ttml", ttml::mp4::TAG, b"").expect("TTML in MP4");
    let document = "<tt xmlns='http://www.w3.org/ns/ttml'><body><div>\
                    <p begin='1s' end='2s'>Where are you going,<br/>so late at night?</p>\
                    <p begin='2s' end='3s'>Home.</p></div></body></tt>";
    bencher.bench_local(|| read(&demuxed, black_box(document.as_bytes()), None));
}

/// A timed text track, as FFmpeg writes one's sample entry.
fn mov_text() -> Demuxed {
    let style = [&[0; 4][..], &[0, 1, 0, 18], &[0xFF; 4]].concat();
    let entry = [
        &[0, 0, 0, 0, 1, 0xFF][..],
        &[0, 0, 0, 0xFF],
        &[0; 8],
        &style,
    ]
    .concat();
    Demuxed::of("mov_text", mov_text::TAG, &entry).expect("timed text")
}

/// A timed text sample of `text` and `boxes`.
fn tx3g(text: &str, boxes: &[Vec<u8>]) -> Vec<u8> {
    let length = u16::try_from(text.len())
        .expect("a short line")
        .to_be_bytes();
    [&length[..], text.as_bytes(), &boxes.concat()].concat()
}

#[divan::bench]
fn mov_text_sample(bencher: Bencher) {
    let demuxed = mov_text();
    // "so late" italic.
    let styl = [&[0, 1, 0, 21, 0, 28][..], &[0, 1, 2, 18], &[0xFF; 4]].concat();
    let sample = tx3g(
        "Where are you going,\nso late at night?",
        &[boxed(b"styl", &styl)],
    );
    bencher.bench_local(|| read(&demuxed, black_box(&sample), None));
}

#[divan::bench]
fn mov_text_karaoke(bencher: Bencher) {
    let demuxed = mov_text();
    // A word every half second.
    let events = [
        (500u32, 0u16, 6u16),
        (1000, 6, 10),
        (1500, 10, 14),
        (2000, 14, 20),
    ];
    let events: Vec<u8> = events
        .iter()
        .flat_map(|&(end, first, past)| {
            [
                &end.to_be_bytes()[..],
                &first.to_be_bytes(),
                &past.to_be_bytes(),
            ]
            .concat()
        })
        .collect();
    let krok = [&[0, 0, 0, 0, 0, 4][..], &events].concat();
    let sample = tx3g("Where are you going,", &[boxed(b"krok", &krok)]);
    bencher.bench_local(|| read(&demuxed, black_box(&sample), None));
}
