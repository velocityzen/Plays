use super::*;
use crate::webvtt::{matroska, mp4};

/// A box of `kind` holding `content`.
fn boxed(kind: &[u8; 4], content: &[u8]) -> Vec<u8> {
    let size = u32::try_from(content.len() + 8).unwrap();
    [&size.to_be_bytes()[..], kind, content].concat()
}

/// A cue's times, and its texts' words, colours and whether they're
/// placed.
type Given = (f64, Option<f64>, Vec<(String, Option<u32>, bool)>);

/// The cues a packet of `demuxed`'s holding `data` gives.
fn given(
    demuxed: &Demuxed,
    data: &[u8],
    addition: Option<&[u8]>,
    times: (f64, Option<f64>),
) -> Vec<Given> {
    let mut cues = Vec::new();
    demuxed.cues(data, addition, times, |start, end, texts| {
        let texts = texts
            .into_iter()
            .map(|text| (text.text, text.spans[0].color, text.cue_box.is_some()))
            .collect();
        cues.push((start, end, texts));
    });
    cues
}

#[test]
fn streams_ffmpeg_cant_decode_are_known_by_their_codec_tag_and_header() {
    let entry = boxed(b"vttC", b"WEBVTT\n\nSTYLE\n::cue { color: red }\n");
    let Some(Demuxed::Mp4Webvtt(header)) = Demuxed::of("none", mp4::TAG, &entry) else {
        panic!("WebVTT in MP4");
    };
    assert_ne!(header, Header::default());
    let Some(Demuxed::MatroskaWebvtt(header)) =
        Demuxed::of("none", 0, b"WEBVTT\n\nSTYLE\n::cue { color: red }\n")
    else {
        panic!("WebVTT in Matroska");
    };
    assert_ne!(header, Header::default());
    for tag in [ttml::mp4::TAG, ttml::mp4::ISMV_TAG] {
        assert_eq!(Demuxed::of("ttml", tag, b""), Some(Demuxed::Ttml(tag)));
    }
    for (codec, tag, extradata) in [
        ("none", 0, &b""[..]),
        ("webvtt", mp4::TAG, b""),
        ("subrip", 0, b"WEBVTT"),
        ("ttml", 0, b""),
        ("none", ttml::mp4::TAG, b""),
    ] {
        assert_eq!(Demuxed::of(codec, tag, extradata), None, "{codec}");
    }
    let codecs = [
        Demuxed::Mp4Webvtt(Header::default()),
        Demuxed::MatroskaWebvtt(Header::default()),
        Demuxed::Ttml(ttml::mp4::TAG),
    ]
    .map(|demuxed| demuxed.codec());
    assert_eq!(codecs, ["webvtt", "webvtt", "ttml"]);
}

#[test]
fn a_packets_cues_are_read_as_its_container_holds_them() {
    let header = "WEBVTT\n\nSTYLE\n::cue(#red) { color: red }\n";
    // MP4's: a sample's cues at once.
    let mp4 = Demuxed::of("none", mp4::TAG, &boxed(b"vttC", header.as_bytes())).unwrap();
    let first = [boxed(b"iden", b"red"), boxed(b"payl", b"One")].concat();
    let second = [boxed(b"sttg", b"line:0"), boxed(b"payl", b"Two")].concat();
    let sample = [boxed(b"vttc", &first), boxed(b"vttc", &second)].concat();
    assert_eq!(
        given(&mp4, &sample, None, (1.0, Some(2.0))),
        [(
            1.0,
            Some(2.0),
            vec![
                ("One".to_owned(), Some(0xFF_0000), false),
                ("Two".to_owned(), None, true)
            ]
        )]
    );
    assert_eq!(given(&mp4, &boxed(b"vtte", b""), None, (2.0, None)), []);
    let blank = boxed(b"vttc", &boxed(b"payl", b" "));
    assert_eq!(given(&mp4, &blank, None, (2.0, None)), []);
    // Matroska's: a block's, its settings and identifier beside it.
    let mkv = Demuxed::of("none", 0, header.as_bytes()).unwrap();
    assert_eq!(
        given(&mkv, b"Hi", Some(b"line:0\nred"), (3.0, Some(4.0))),
        [(
            3.0,
            Some(4.0),
            vec![("Hi".to_owned(), Some(0xFF_0000), true)]
        )]
    );
    assert_eq!(
        given(&mkv, b"a\xFF", Some(b"\xFF\nred"), (3.0, None)),
        [(
            3.0,
            None,
            vec![("a\u{FFFD}".to_owned(), Some(0xFF_0000), false)]
        )]
    );
    assert_eq!(
        given(&mkv, b"Hi", None, (3.0, None)),
        [(3.0, None, vec![("Hi".to_owned(), None, false)])]
    );
    assert_eq!(given(&mkv, b"\n", None, (3.0, None)), []);
    assert_eq!(matroska::ADDITION, 1);
    // TTML's: a sample's document, each change in it.
    let ttml = Demuxed::Ttml(ttml::mp4::TAG);
    let document = "<tt xmlns='http://www.w3.org/ns/ttml'><body>\
                    <p begin='1s' end='2s'>a</p><p begin='3s' end='4s'>b</p></body></tt>";
    let words = |cues: Vec<Given>| {
        cues.into_iter()
            .map(|(start, end, texts)| (start, end, texts[0].0.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        words(given(&ttml, document.as_bytes(), None, (0.0, Some(5.0)))),
        [
            (1.0, Some(2.0), "a".to_owned()),
            (3.0, Some(4.0), "b".to_owned())
        ]
    );
    assert_eq!(given(&ttml, b"WEBVTT", None, (0.0, None)), []);
}
