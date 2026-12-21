//! Samples of subtitles: FFmpeg's, put in `ignore/subtitles`, and others
//! put in `ignore/`.

use super::tests::{cues_in, pictures, played};
use super::*;
use subtitles::{Placement, Text};

use crate::testing::sample;

#[test]
fn ffmpegs_picture_samples_show_what_ffmpeg_decodes_of_them() {
    let video = Video::default();
    let shown = |name, stream| sample(name).map(|path| pictures(&cues_in(&path, stream, &video)));
    // A display set of two objects, a segment a packet.
    if let Some(shown) = shown("pgs_sub.sup", 0) {
        assert_eq!(shown, [(67, 2)]);
    }
    if let Some(shown) = shown("supsample.mkv", 1) {
        assert_eq!(shown, [(1001, 1), (9009, 0)]);
    }
    // HD DVD's subpictures, which FFmpeg reads as PGS and can't decode.
    if let Some(shown) = shown("Subpictures_20.sup", 0) {
        assert_eq!(shown, []);
    }
    // Some subpictures' packets out of time order, one a picture's halves.
    if let Some(shown) = shown("vobsub.idx", 0) {
        assert_eq!(shown.len(), 43, "{shown:?}");
        assert!(shown.iter().all(|&(_, pictures)| pictures == 1));
        assert_eq!(
            shown[..6],
            [
                (132_499, 1),
                (147_355, 1),
                (180_797, 1),
                (183_433, 1),
                (185_910, 1),
                (188_663, 1)
            ]
        );
    }
    if let Some(shown) = shown("dvbsubtest_filter.ts", 2) {
        let mut counts = [0; 3];
        for (_, pictures) in shown {
            counts[pictures] += 1;
        }
        assert_eq!(counts, [10, 6, 30], "of none, one and two pictures");
    }
}

/// Lines played: each when it starts, in milliseconds, and its text.
type Lines = &'static [(i64, &'static str)];

/// FFmpeg's text samples: how many lines each plays, and some of them.
const TEXT_SAMPLES: [(&str, usize, Lines); 11] = [
    (
        "MovText_capability_tester.mp4",
        3,
        &[
            (970, "- Test 1.\n- Test 2."),
            (3050, "Test 3."),
            (5850, "- Test 4.\n- Test 5."),
        ],
    ),
    (
        "WebVTT_capability_tester.vtt",
        15,
        &[
            (11_000, "We are in New York City\nRandom line added"),
            (
                30_500,
                "Didn't we talk about\nenough in that conversation? {I'm not an ASS comment}",
            ),
            (50_000, "This event and the following\none have CLRF"),
            (3_540_123, "Obiwan Kenobi"),
        ],
    ),
    (
        "WebVTT_extended_tester.vtt",
        12,
        &[
            (
                38_000,
                "I want to 愛(あい) love you\nThat's not proper English!",
            ),
            (3_300_000, "Transcrit par Célestes™"),
        ],
    ),
    (
        "1ededcbd7b.ass",
        8,
        &[(12_740, "i"), (1_432_820, "Wing Fling Hazard!")],
    ),
    (
        "a9-misc.ssa",
        35,
        &[
            (2420, "All Japan Boys Soccer Tournament Opens!"),
            (67_600, "Naifu no sasatta haato ga uzuku"),
            (1_547_980, "Or sadness"),
        ],
    ),
    (
        "SAMI_capability_tester.smi",
        9,
        &[
            (0, "Pres. John F. Kennedy"),
            (73_000, "End of:\nPresident John F. Kennedy Speech"),
        ],
    ),
    // Its last two clear, as FFmpeg reads them.
    (
        "sami-div.smi",
        4,
        &[
            (2000, "Narrator: This is a simple caption file"),
            (4000, "that uses DIV markup."),
            (
                6000,
                "Everything is probably centered although we try some alignment.",
            ),
            (8000, "This caption should be right aligned"),
        ],
    ),
    // Its second, which FFmpeg turns away, clears.
    (
        "sami-table.smi",
        4,
        &[
            (2000, "Narrator:\nThis is a simple caption file"),
            (
                6000,
                "Everything is probably centered\nalthough we try some alignment.",
            ),
            (8000, "This caption should be\nright aligned"),
            (
                10_000,
                "♪ and this caption should be\nsurrounded by musical notes. ♪",
            ),
        ],
    ),
    // Its two lines of no length show nothing.
    (
        "SubRip_capability_tester.srt",
        35,
        &[
            (20_501, "This text should be in the normal position..."),
            (31_501, "First text"),
            (33_500, "Second, it shouldn't overlap first"),
        ],
    ),
    // Out of order, and a byte that isn't UTF-8 left out, as FFmpeg
    // leaves it.
    (
        "badsyntax.srt",
        10,
        &[
            (1000, "<<<<<< Antes <<<<<<\nEla é hum..."),
            (
                290_430,
                "<<flash gordon\npisode 4\nsaison 1>\nwww.SeriesSub.com>",
            ),
            (7_860_738, "<<< ÓÍÀÊÑ ÒÈÉÌ < 2015 > UNACS TEAM >>>"),
        ],
    ),
    (
        "MicroDVD_capability_tester.sub",
        10,
        &[
            (40_000, "foo\nbar\nbla"),
            (56_000, "back to"),
            (60_000, "the future"),
            (192_000, "...to the end of the presentation"),
        ],
    ),
];

#[test]
fn ffmpegs_text_samples_play_their_lines_in_time_order() {
    for (name, count, lines) in TEXT_SAMPLES {
        let Some(path) = sample(name) else {
            continue;
        };
        let played: Vec<_> = played(&path, 0, &Video::default())
            .into_iter()
            .map(|(start, text)| ((start * 1000.0).round() as i64, text))
            .collect();
        assert_eq!(played.len(), count, "{name}: {played:?}");
        assert!(
            played.is_sorted_by_key(|(start, _)| *start),
            "{name}: {played:?}"
        );
        for &(at, text) in lines {
            let line = (at, text.to_owned());
            assert!(played.contains(&line), "{name}: {line:?} in {played:?}");
        }
    }
}

#[test]
fn ffmpegs_text_samples_keep_how_their_lines_look() {
    let texts = |name, at: f64| {
        let path = sample(name)?;
        let cues = cues_in(&path, 0, &Video::default());
        let shown = cues.into_iter().filter(|cue| (cue.start - at).abs() < 1e-3);
        let texts = shown.flat_map(|cue| cue.content.into_iter().flat_map(|c| c.texts.clone()));
        Some(texts.collect::<Vec<_>>())
    };
    let colours = |text: &Text| {
        let spans = text.spans.iter().map(|span| span.color);
        spans.collect::<Vec<_>>()
    };
    if let Some([text]) = texts("SubRip_capability_tester.srt", 1.5).as_deref() {
        let colours = colours(text);
        for colour in [0x00_00FF, 0xFF_0000, 0x00_0000] {
            assert!(colours.contains(&Some(colour)), "{colours:?}");
        }
        assert_eq!(text.fonts, [Arc::from("Webdings")]);
    }
    // Its lines of no length, at 0 and 4.5 s.
    for at in [0.0, 4.5] {
        if let Some(texts) = texts("SubRip_capability_tester.srt", at) {
            assert!(texts.is_empty(), "at {at}: {texts:?}");
        }
    }
    if let Some(placed) = texts("SubRip_capability_tester.srt", 22.501) {
        let placed: Vec<_> = placed.iter().map(|text| text.placement).collect();
        assert_eq!(
            placed,
            [Placement::Top, Placement::Middle, Placement::Bottom]
        );
    }
    if let Some([text]) = texts("WebVTT_capability_tester.vtt", 30.5).as_deref() {
        let looks: Vec<_> = text
            .spans
            .iter()
            .map(|span| (span.len, span.bold, span.italic))
            .collect();
        assert_eq!(
            &looks[1..4],
            [(5, true, false), (5, true, true), (7, true, false)]
        );
    }
    if let Some([text]) = texts("WebVTT_capability_tester.vtt", 30.0).as_deref() {
        assert!(text.cue_box.is_some(), "placed by its settings");
    }
    // Its karaoke, a syllable a span.
    if let Some([text]) = texts("a9-misc.ssa", 67.6).as_deref() {
        assert_eq!(text.spans.len(), 15);
        assert!(text.styled.is_some());
    }
    if let Some([text]) = texts("MicroDVD_capability_tester.sub", 52.0).as_deref() {
        assert!(text.spans[0].italic && text.spans[0].bold && text.spans[0].underline);
    }
}

#[test]
fn timed_text_a_remux_moved_to_the_top_shows_at_the_bottom() {
    // Its subtitles' region, a band at the bottom of its picture, put at
    // the top by the remux that made it, as other players don't place
    // them.
    let Some(path) = crate::testing::ignored("embeddedmov_textexcerpt.mp4") else {
        return;
    };
    let cues = cues_in(&path, 2, &Video::default());
    let texts: Vec<_> = (cues.iter())
        .flat_map(|cue| cue.content.iter().flat_map(|content| &content.texts))
        .collect();
    assert!(!texts.is_empty(), "it has lines");
    for text in texts {
        let rect = text.text_box.as_ref().expect("boxed").rect;
        assert!(rect[1] > 0.8 && rect[3] == 1.0, "{:?}: {rect:?}", text.text);
    }
}

/// Lines read whole from pictures: one with no end ending as the next
/// starts, those that only clear the screen left out, those whose
/// packets come out of time order in order, and a last one with nothing
/// after it to end it left out.
#[test]
fn reads_the_lines_of_pictures_that_show() {
    let stop = AtomicBool::new(false);
    let read = |name, stream| {
        sample(name).map(|path| lines((&path, stream), &Video::default(), 0.0, &stop).unwrap())
    };
    // A picture, then one clearing it.
    if let Some(read) = read("supsample.mkv", 1) {
        assert_eq!(read, [(1.001, 9.009)]);
    }
    // 36 pages of pictures, each 15 seconds long, and 10 that clear them.
    if let Some(read) = read("dvbsubtest_filter.ts", 2) {
        assert_eq!(read.len(), 36);
        assert!(
            read.iter()
                .all(|(start, end)| (end - start - 15.0).abs() < 1e-6),
            "{read:?}"
        );
    }
    if let Some(read) = read("vobsub.idx", 0) {
        assert_eq!(read.len(), 43);
        assert!(read.is_sorted_by(|a, b| a.0 <= b.0), "{read:?}");
        assert_eq!(read[..2], [(132.499, 137.459), (147.355, 152.088)]);
    }
    if let Some(read) = read("pgs_sub.sup", 0) {
        assert_eq!(read, []);
    }
}

/// An HLS playlist of subtitles on disk is a file of subtitles, Plays
/// reading it, as it plays one: Apple's English lines, from 0 s on. Its
/// tracks are Plays' to find too.
#[test]
fn an_hls_playlist_of_subtitles_plays_its_lines() {
    let Some(defined) =
        crate::testing::defined_hls("external apple subtitles", "s1/en", "fileSequence")
    else {
        return;
    };
    let tracks = added(&defined, None).unwrap();
    assert_eq!(tracks.len(), 1, "{tracks:?}");
    let lines = played(&defined, 0, &Video::default());
    assert!(lines.len() > 5, "{lines:?}");
    assert!(
        lines.windows(2).all(|pair| pair[0].0 <= pair[1].0),
        "{lines:?}"
    );
    // Written with a byte order mark, which FFmpeg takes for no playlist.
    let marked = defined.with_file_name("marked.m3u8");
    let text = std::fs::read_to_string(&defined).unwrap();
    std::fs::write(&marked, format!("\u{feff}{text}")).unwrap();
    assert!(ffmpeg_safe::input_file(&marked).is_err());
    let tracks = added(&marked, None).unwrap();
    assert_eq!(tracks.len(), 1, "{tracks:?}");
}
