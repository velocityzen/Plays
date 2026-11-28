use super::*;
use crate::Placement;
use crate::testing::{mov_text_entry, mov_text_mp4, mov_text_mp4_on, mov_text_sample, webvtt_mp4};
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
    // Ticks of 2 ms.
    demuxed.cues(data, addition, times, 0.002, |start, end, texts| {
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
    let entry = mov_text_entry(0, [0, 0]);
    let Some(Demuxed::MovText(read)) = Demuxed::of("mov_text", mov_text::TAG, &entry) else {
        panic!("timed text");
    };
    assert_eq!(read.placement, Placement::Top);
    for (codec, tag, extradata) in [
        ("none", 0, &b""[..]),
        ("webvtt", mp4::TAG, b""),
        ("subrip", 0, b"WEBVTT"),
        ("ttml", 0, b""),
        ("none", ttml::mp4::TAG, b""),
        // QuickTime's own text, FFmpeg's.
        ("mov_text", u32::from_le_bytes(*b"text"), &entry),
        ("subrip", mov_text::TAG, b""),
    ] {
        assert_eq!(Demuxed::of(codec, tag, extradata), None, "{codec}");
    }
    let codecs = [
        Demuxed::Mp4Webvtt(Header::default()),
        Demuxed::MatroskaWebvtt(Header::default()),
        Demuxed::Ttml(ttml::mp4::TAG),
        Demuxed::MovText(mov_text::Entry::default()),
    ]
    .map(|demuxed| demuxed.codec());
    assert_eq!(codecs, ["webvtt", "webvtt", "ttml", "mov_text"]);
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
    // Timed text's: a sample's, each time its karaoke changes it, counted
    // in the track's ticks.
    let movtext = Demuxed::MovText(mov_text::Entry::default());
    let krok = [
        &250u32.to_be_bytes()[..],
        &[0, 1],
        &500u32.to_be_bytes(),
        &[0, 0, 0, 2],
    ]
    .concat();
    let sample = mov_text_sample("Hi", &[(b"krok", krok)]);
    let times = |cues: Vec<Given>| {
        cues.into_iter()
            .map(|(start, end, texts)| (start, end, texts.len()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        times(given(&movtext, &sample, None, (1.0, Some(3.0)))),
        [
            (1.0, Some(1.5), 1),
            (1.5, Some(2.0), 1),
            (2.0, Some(3.0), 1)
        ]
    );
    assert_eq!(given(&movtext, &[0, 0], None, (1.0, None)), []);
    assert_eq!(given(&movtext, &[0], None, (1.0, None)), []);
}

#[test]
fn an_mp4_webvtt_tracks_header_is_its_files_sample_entrys() {
    let given_header = Demuxed::of("none", mp4::TAG, b"").unwrap();
    assert_eq!(
        given_header,
        Demuxed::Mp4Webvtt(Header::default()),
        "FFmpeg's"
    );
    assert!(given_header.in_moov());
    let others = [
        Demuxed::MatroskaWebvtt(Header::default()),
        Demuxed::Ttml(ttml::mp4::TAG),
    ];
    assert!(!others.iter().any(Demuxed::in_moov));
    let movie = moov::Movie::default();
    let track = moov::Track {
        code: *b"wvtt",
        entry: boxed(b"vttC", b"WEBVTT\n\nSTYLE\n::cue { color: red }\n"),
        ..moov::Track::default()
    };
    let read = given_header.clone().in_track(&movie, &track);
    let sample = boxed(b"vttc", &boxed(b"payl", b"Hi"));
    assert_eq!(
        given(&read, &sample, None, (1.0, None)),
        [(1.0, None, vec![("Hi".to_owned(), Some(0xFF_0000), false)])]
    );
    // Another kind of track's, or another stream, as they are.
    let timed_text = moov::Track {
        code: *b"tx3g",
        ..track.clone()
    };
    assert_eq!(
        given_header.clone().in_track(&movie, &timed_text),
        given_header
    );
    let ttml = Demuxed::Ttml(ttml::mp4::TAG);
    assert_eq!(ttml.clone().in_track(&movie, &track), ttml);
    // Read from its file, by its stream's ID.
    let folder = std::env::temp_dir().join("subtitles-tests/demuxed");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("webvtt.mp4");
    let header = "WEBVTT\n\nSTYLE\n::cue { color: red }\n";
    std::fs::write(&path, webvtt_mp4(header, &[(500, &[])])).unwrap();
    assert_eq!(given_header.clone().in_file(&path, 1), read);
    assert_eq!(given_header.clone().in_file(&path, 2), given_header);
    assert_eq!(ttml.clone().in_file(&path, 1), ttml);
}

#[test]
fn a_timed_text_tracks_region_on_its_picture_is_its_files() {
    let given_entry = Demuxed::of("mov_text", mov_text::TAG, &mov_text_entry(0, [0, 0])).unwrap();
    assert!(given_entry.in_moov());
    let track = moov::Track {
        id: 1,
        region: moov::Region {
            x: 0.0,
            y: 240.0,
            width: 640.0,
            height: 240.0,
        },
        code: *b"tx3g",
        entry: Vec::new(),
    };
    let movie = moov::Movie {
        size: Some((640.0, 480.0)),
        tracks: vec![track.clone()],
    };
    let Demuxed::MovText(entry) = given_entry.clone() else {
        panic!("timed text");
    };
    let framed = Demuxed::MovText(mov_text::Entry {
        frame: Some(mov_text::Frame {
            picture: (640.0, 480.0),
            region: [0.0, 240.0, 640.0, 240.0],
        }),
        ..entry
    });
    assert_eq!(given_entry.clone().in_track(&movie, &track), framed);
    // Its cues in its region, where it has one.
    let sample = mov_text_sample("Hi", &[]);
    let placed = |demuxed: &Demuxed| given(demuxed, &sample, None, (1.0, None))[0].2[0].2;
    assert!(placed(&framed));
    assert!(!placed(&given_entry));
    // No picture, or another kind of track's, as it is.
    let pictureless = moov::Movie::default();
    assert_eq!(
        given_entry.clone().in_track(&pictureless, &track),
        given_entry
    );
    let webvtt = moov::Track {
        code: *b"wvtt",
        ..track.clone()
    };
    assert_eq!(given_entry.clone().in_track(&movie, &webvtt), given_entry);
    // Read from its file, by its stream's ID.
    let folder = std::env::temp_dir().join("subtitles-tests/demuxed");
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("timed-text.mp4");
    let samples = [(500, sample.clone())];
    let file = mov_text_mp4_on(
        &mov_text_entry(0, [0, 0]),
        &samples,
        ((640, 480), [0, 240, 640, 240]),
    );
    std::fs::write(&path, file).unwrap();
    assert_eq!(given_entry.clone().in_file(&path, 1), framed);
    assert_eq!(given_entry.clone().in_file(&path, 2), given_entry);
    let unplaced = folder.join("unplaced-timed-text.mp4");
    std::fs::write(
        &unplaced,
        mov_text_mp4(&mov_text_entry(0, [0, 0]), &samples),
    )
    .unwrap();
    let Demuxed::MovText(read) = given_entry.clone().in_file(&unplaced, 1) else {
        panic!("timed text");
    };
    assert_eq!(read.frame, None, "a track as big as nothing");
}
