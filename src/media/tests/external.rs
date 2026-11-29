use super::*;
use subtitles::testing::{pgs, webvtt_mkv, webvtt_mp4};
use subtitles::{Placement, Text};

use crate::media::subtitles::tests::cue_of;
use crate::ui::testing::sample;

fn naming(middle: &str) -> Naming {
    Naming::parse(middle)
}

/// A whole file ending partway through a character isn't UTF-8; the
/// start of a longer one cut there by the sample may be.
#[test]
fn a_file_ending_partway_through_a_character_is_named_an_encoding() {
    let cafe = "Caf\u{e9}".as_bytes();
    let cut = &cafe[..cafe.len() - 1];
    assert_ne!(encoding(cut, true), None);
    assert_eq!(encoding(cut, false), None);
}

#[test]
fn reads_names() {
    assert_eq!(naming(""), Naming::default());
    let english = Naming {
        language: Some("en".into()),
        ..Naming::default()
    };
    assert_eq!(naming("en"), english);
    assert_eq!(naming("EN"), english);
    assert_eq!(
        naming("eng.forced"),
        Naming {
            language: Some("eng".into()),
            forced: true,
            ..Naming::default()
        }
    );
    assert_eq!(
        naming("English.SDH"),
        Naming {
            language: Some("eng".into()),
            hearing_impaired: true,
            ..Naming::default()
        }
    );
    assert!(naming("en.hi").hearing_impaired);
    assert_eq!(naming("hi").language.as_deref(), Some("hi"));
    assert_eq!(naming("pt-BR").language.as_deref(), Some("pt-BR"));
    assert_eq!(
        naming("2_English"),
        Naming {
            language: Some("eng".into()),
            ..Naming::default()
        }
    );
    assert_eq!(
        naming("en.Director's_Cut"),
        Naming {
            language: Some("en".into()),
            title: Some("Director's Cut".into()),
            ..Naming::default()
        }
    );
    assert_eq!(naming("Commentary").title.as_deref(), Some("Commentary"));
}

#[test]
fn finds_files_for_a_video() {
    let dir = crate::files::test_folder("find-external");
    fs::create_dir_all(dir.join("Subs").join("movie")).unwrap();
    for name in [
        "Movie.mkv",
        "Movie.srt",
        "movie.en.forced.ASS",
        "Movie 2.srt",
        "Movie.nfo",
        "Other.srt",
        "Movie.de.idx",
        "Movie.de.sub",
        "Movie.fr.sub",
        "Movie.ja.MKS",
        "Subs/Movie.es.vtt",
        "Subs/movie/2_English.srt",
    ] {
        fs::write(dir.join(name), "").unwrap();
    }
    let found: Vec<(String, Naming)> = find(&dir.join("Movie.mkv"))
        .into_iter()
        .map(|found| {
            let path = found.path.strip_prefix(&dir).unwrap();
            (path.to_string_lossy().into_owned(), found.naming)
        })
        .collect();
    let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Movie.de.idx",
            "movie.en.forced.ASS",
            "Movie.fr.sub",
            "Movie.ja.MKS",
            "Movie.srt",
            "Subs/Movie.es.vtt",
            "Subs/movie/2_English.srt",
        ]
    );
    assert!(found[1].1.forced);
    assert_eq!(found[3].1.language.as_deref(), Some("ja"));
    assert_eq!(found[4].1, Naming::default());
    assert_eq!(found[6].1.language.as_deref(), Some("eng"));
}

/// On a share far away each look at a file is a trip: only those named
/// for the video, or its folders, are looked at, and the folder's listing
/// says what each is. Only a link is looked at again, to follow it.
#[cfg(unix)]
#[test]
fn only_entries_named_for_it_are_looked_at_and_only_links_again() {
    use std::os::unix::fs::symlink;
    let dir = crate::files::test_folder("find-looked-at");
    let elsewhere = dir.join("elsewhere");
    fs::create_dir_all(elsewhere.join("Subtitles")).unwrap();
    // A folder named as a file is, not one.
    fs::create_dir_all(dir.join("Movie.it.srt")).unwrap();
    for name in [
        "Movie.mkv",
        "Movie.en.srt",
        "elsewhere/French.srt",
        "elsewhere/Notes.txt",
        "elsewhere/Subtitles/Movie.de.srt",
    ] {
        fs::write(dir.join(name), "").unwrap();
    }
    for (to, name) in [
        ("French.srt", "Movie.fr.srt"),
        ("Subtitles", "Subs"),
        // Not a subtitle file's name, another video's, and another folder.
        ("Notes.txt", "Notes.txt"),
        ("French.srt", "Movie 2.srt"),
        ("Subtitles", "Extras"),
    ] {
        symlink(elsewhere.join(to), dir.join(name)).unwrap();
    }
    let found: Vec<PathBuf> = find(&dir.join("Movie.mkv"))
        .into_iter()
        .map(|found| found.path.strip_prefix(&dir).unwrap().to_owned())
        .collect();
    assert_eq!(
        found,
        [
            Path::new("Movie.en.srt"),
            Path::new("Movie.fr.srt"),
            Path::new("Subs/Movie.de.srt"),
        ]
    );
    let mut followed: Vec<PathBuf> = crate::media::source::FOLLOWED
        .lock()
        .unwrap()
        .iter()
        .filter_map(|path| path.strip_prefix(&dir).ok().map(Path::to_owned))
        .collect();
    followed.sort();
    assert_eq!(followed, [Path::new("Movie.fr.srt"), Path::new("Subs")]);
}

#[test]
fn tells_text_encodings() {
    let dir = crate::files::test_folder("encodings");
    fs::create_dir_all(&dir).unwrap();
    let utf8 = dir.join("utf8.srt");
    fs::write(&utf8, "1\n00:00:01,000 --> 00:00:02,000\nПривет, мир\n").unwrap();
    assert_eq!(text_encoding(&utf8), None);
    let (cp1251, _, _) = encoding_rs::WINDOWS_1251
        .encode("1\n00:00:01,000 --> 00:00:02,000\nПривет, как дела? Это субтитры.\n");
    let path = dir.join("cp1251.srt");
    fs::write(&path, &cp1251).unwrap();
    assert_eq!(text_encoding(&path), Some("windows-1251"));
    for name in [
        "disc.sup",
        "disc.idx",
        "tracks.mks",
        "film.ttml",
        "film.dfxp",
    ] {
        let untold = dir.join(name);
        fs::write(&untold, &cp1251).unwrap();
        assert_eq!(text_encoding(&untold), None, "{name}");
    }

    // A file ending partway through a character isn't UTF-8; one longer
    // than what's read of it, cut there, is.
    let text = "1\n00:00:01,000 --> 00:00:02,000\nCaf\u{e9}\n".as_bytes();
    let cut = dir.join("cut.srt");
    fs::write(&cut, &text[..text.len() - 2]).unwrap();
    assert_ne!(text_encoding(&cut), None);
    let long = dir.join("long.srt");
    let sample = usize::try_from(ENCODING_SAMPLE_BYTES).unwrap();
    fs::write(&long, format!("a{}", "\u{e9}".repeat(sample))).unwrap();
    assert_eq!(text_encoding(&long), None);
}

/// A folder of the test's own, `test`, holding `files`, each named and
/// what it holds.
fn folder_of(test: &str, files: &[(&str, &str)]) -> PathBuf {
    let folder = crate::files::test_folder(test);
    fs::create_dir_all(&folder).unwrap();
    for (name, contents) in files {
        fs::write(folder.join(name), contents).unwrap();
    }
    folder
}

#[test]
fn a_vobsub_indexs_languages_are_tracks_of_their_own() {
    let index = "# VobSub index file, v7\nsize: 720x480\n\n\
                 id: en, index: 0\ntimestamp: 00:00:01:000, filepos: 000000000\n\n\
                 id: de, index: 1\nalt: Deutsch\ntimestamp: 00:00:02:000, filepos: 000000000\n";
    let folder = folder_of(
        "vobsub-languages",
        &[("Movie.idx", index), ("Movie.sub", "")],
    );
    let path = folder.join("Movie.idx");
    let found = Found {
        path: path.clone(),
        naming: Naming::default(),
    };
    let tracks: Vec<_> = found
        .tracks()
        .unwrap()
        .into_iter()
        .map(|track| (track.index, track.language, track.title, track.file))
        .collect();
    let file = |stream| {
        Some(FileStream {
            path: path.clone(),
            stream,
        })
    };
    assert_eq!(
        tracks,
        [
            (0, Some("en".to_owned()), None, file(0)),
            (
                1,
                Some("de".to_owned()),
                Some("Deutsch".to_owned()),
                file(1)
            ),
        ]
    );
}

/// The cues of stream `stream` of the file at `path`, played with `video`.
fn cues_in(path: &Path, stream: usize, video: &Video) -> Vec<Cue> {
    let (mut decoder, mut file) =
        SubtitleFile::open((path, stream), 0, video, &AtomicBool::new(false)).unwrap();
    let mut cues = Vec::new();
    while let Some(due) = file.next(f64::INFINITY) {
        due.cues(&mut decoder, 0.0, |cue| cues.push(cue));
    }
    cues
}

/// The texts of the cues in stream `stream` of the file at `path`, played
/// with `video`, and when each starts.
fn played(path: &Path, stream: usize, video: &Video) -> Vec<(f64, String)> {
    let cues = cues_in(path, stream, video);
    let texts = cues.iter().flat_map(|cue| {
        let texts = cue.content.iter().flat_map(|content| &content.texts);
        texts.map(|text| (cue.start, text.text.clone()))
    });
    texts.collect()
}

/// When each cue starts, in whole milliseconds, and how many pictures it
/// shows.
fn pictures(cues: &[Cue]) -> Vec<(i64, usize)> {
    cues.iter()
        .map(|cue| {
            let shown = cue
                .content
                .as_ref()
                .map_or(0, |content| content.bitmaps.len());
            ((cue.start * 1000.0).round() as i64, shown)
        })
        .collect()
}

#[test]
fn a_sup_files_segments_are_decoded_in_its_order_each_composition_timed_last() {
    // As a Blu-ray's: the segments after each composition are decoded a
    // tenth of a second before it shows.
    let mut sup = pgs((1920, 1080), (100, 900), (200, 50));
    let mut at = 0;
    while let Some(header) = sup.get_mut(at..at + 13) {
        let length = usize::from(u16::from_be_bytes([header[11], header[12]]));
        if header[10] != 0x16 {
            let pts = u32::from_be_bytes([header[2], header[3], header[4], header[5]]);
            header[2..6].copy_from_slice(&(pts - 9_000).to_be_bytes());
        }
        at += 13 + length;
    }
    let folder = crate::files::test_folder("sup-order");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("Movie.sup");
    fs::write(&path, sup).unwrap();
    let cues = cues_in(&path, 0, &Video::default());
    assert_eq!(pictures(&cues), [(1000, 1), (2000, 0)]);
    // A seek goes back to a display set's start, never into one.
    let stop = AtomicBool::new(false);
    let (mut decoder, mut file) =
        SubtitleFile::open((&path, 0), 0, &Video::default(), &stop).unwrap();
    file.seek(LOOKBACK + 1.95);
    let mut cues = Vec::new();
    while let Some(due) = file.next(f64::INFINITY) {
        due.cues(&mut decoder, 0.0, |cue| cues.push(cue));
    }
    assert_eq!(pictures(&cues), [(2000, 0)]);
}

#[test]
fn a_text_files_line_of_no_length_shows_nothing_a_matroska_blocks_till_the_next() {
    let srt = "1\n00:00:01,000 --> 00:00:01,000\nNothing\n\n\
               2\n00:00:02,000 --> 00:00:03,000\nHello\n";
    let folder = folder_of("no-length", &[("Movie.srt", srt)]);
    let video = Video::default();
    let shown = |path: &Path| {
        let cues = cues_in(path, 0, &video);
        let shown = cues.iter().map(|cue| {
            let texts = cue.content.iter().flat_map(|content| &content.texts);
            let words: Vec<_> = texts.map(|text| text.text.as_str()).collect();
            (cue.start, cue.end, words.join("\n"))
        });
        shown.collect::<Vec<_>>()
    };
    assert_eq!(
        shown(&folder.join("Movie.srt")),
        [(2.0, Some(3.0), "Hello".to_owned())]
    );
    let mks = crate::media::tests::made::made_from(
        "ffmpeg",
        "external/no-length.mks",
        &[("s.srt", srt)],
        &["-i", "s.srt", "-c:s", "copy", "-f", "matroska"],
    );
    assert_eq!(
        shown(&mks),
        [
            (1.0, None, "Nothing".to_owned()),
            (2.0, Some(3.0), "Hello".to_owned())
        ]
    );
}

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
fn a_files_subtitle_streams_are_its_tracks_each_playing_its_own() {
    let srt = |text| format!("1\n00:00:01,000 --> 00:00:02,000\n{text}\n");
    let (english, french) = (srt("Hello"), srt("Bonjour"));
    let path = crate::media::tests::made::made_from(
        "ffmpeg",
        "external/two-languages.mkv",
        &[("en.srt", &english), ("fr.srt", &french)],
        &[
            "-f",
            "lavfi",
            "-i",
            "color=size=16x16:duration=2",
            "-i",
            "en.srt",
            "-i",
            "fr.srt",
            "-map",
            "0",
            "-map",
            "1",
            "-map",
            "2",
            "-c:v",
            "libx264",
            "-c:s",
            "srt",
            "-metadata:s:s:0",
            "language=eng",
            "-metadata:s:s:1",
            "language=fre",
        ],
    );
    let found = Found {
        path: path.clone(),
        naming: Naming::default(),
    };
    let tracks: Vec<_> = found
        .tracks()
        .unwrap()
        .into_iter()
        .map(|track| (track.index, track.language))
        .collect();
    assert_eq!(
        tracks,
        [(1, Some("eng".to_owned())), (2, Some("fre".to_owned()))]
    );
    let video = Video::default();
    assert_eq!(played(&path, 1, &video), [(1.0, "Hello".to_owned())]);
    assert_eq!(played(&path, 2, &video), [(1.0, "Bonjour".to_owned())]);
    for other in [0, 3] {
        let opened = SubtitleFile::open((&path, other), 0, &video, &AtomicBool::new(false));
        assert!(opened.is_err(), "stream {other}");
    }
}

#[test]
fn subtitles_ffmpeg_demuxes_but_cant_decode_are_tracks_the_crate_reads() {
    let folder = crate::files::test_folder("demuxed");
    fs::create_dir_all(&folder).unwrap();
    let header = "WEBVTT\n\nSTYLE\n::cue(#red) { color: red }\n";
    let red = [(Some("red"), Some("line:0"), "Hi")];
    let mp4 = folder.join("webvtt.mp4");
    let samples = [(500, &[][..]), (500, &red), (1000, &[(None, None, "Bye")])];
    fs::write(&mp4, webvtt_mp4(header, &samples)).unwrap();
    let mkv = folder.join("webvtt.mkv");
    let blocks = [
        (500, 500, "Hi", Some("line:0\nred")),
        (1000, 0, "Bye", None),
    ];
    fs::write(&mkv, webvtt_mkv(header, &blocks)).unwrap();
    let srt = "1\n00:00:00,500 --> 00:00:01,000\nHi\n\n2\n00:00:01,200 --> 00:00:01,800\nBye\n";
    let ttml = crate::media::tests::made::made_from(
        "ffmpeg",
        "external/ttml.mp4",
        &[("s.srt", srt)],
        &[
            "-f",
            "lavfi",
            "-i",
            "color=size=16x16:duration=2",
            "-i",
            "s.srt",
            "-map",
            "0",
            "-map",
            "1",
            "-c:v",
            "libx264",
            "-c:s",
            "ttml",
        ],
    );
    let listed = |path: &Path| {
        let found = Found {
            path: path.to_owned(),
            naming: Naming::default(),
        };
        let tracks = found.tracks().unwrap().into_iter();
        tracks
            .map(|track| (track.index, track.is_text(), track.codec))
            .collect::<Vec<_>>()
    };
    assert_eq!(listed(&mp4), [(0, true, "webvtt".to_owned())]);
    assert_eq!(listed(&mkv), [(0, true, "webvtt".to_owned())]);
    assert_eq!(listed(&ttml), [(1, true, "ttml".to_owned())]);
    let video = Video::default();
    let words = [(0.5, "Hi".to_owned()), (1.0, "Bye".to_owned())];
    assert_eq!(played(&mp4, 0, &video), words);
    assert_eq!(played(&mkv, 0, &video), words);
    assert_eq!(
        played(&ttml, 1, &video),
        [(0.5, "Hi".to_owned()), (1.2, "Bye".to_owned())]
    );
    // Timed on the media's, which starts half a second in, their settings
    // placing the first, their track's header styling it (an MP4's read
    // from its movie, as FFmpeg keeps none), and a block of no length
    // shown till the next.
    let seen = |path: &Path| {
        let stop = AtomicBool::new(false);
        let (mut decoder, mut file) = SubtitleFile::open((path, 0), 0, &video, &stop).unwrap();
        let mut seen = Vec::new();
        while let Some(due) = file.next(f64::INFINITY) {
            due.cues(&mut decoder, 0.5, |cue| {
                let text = &cue.content.as_ref().unwrap().texts[0];
                let style = (text.spans[0].color, text.cue_box.is_some());
                seen.push((cue.start, cue.end, style));
            });
        }
        seen
    };
    assert_eq!(
        seen(&mkv),
        [
            (0.0, Some(0.5), (Some(0xFF_0000), true)),
            (0.5, None, (None, false))
        ]
    );
    assert_eq!(
        seen(&mp4),
        [
            (0.0, Some(0.5), (Some(0xFF_0000), true)),
            (0.5, Some(1.5), (None, false))
        ]
    );
}

#[test]
fn files_of_each_format_ffmpeg_reads_beside_the_video_play() {
    let hello = "Hello there";
    let files = [
        (
            "Movie.aqt",
            "-->> 000025\nHello there\n\n-->> 000075\n\n",
            hello,
        ),
        (
            "Movie.jss",
            "#TIMERES 100\n0:00:01.00 0:00:03.00 D Hello there\n",
            hello,
        ),
        (
            "Movie.mpl",
            "[10][30]Hello there\n[40][50]Bye\n[60][70]Bye\n",
            hello,
        ),
        (
            "Movie.mpl2",
            "[10][30]Hello there\n[40][50]Bye\n[60][70]Bye\n",
            hello,
        ),
        ("Movie.pjs", "10,30,\"Hello there\"\n", hello),
        (
            "Movie.rt",
            "<window duration=\"0:00:10.00\">\n<time begin=\"1.00\" end=\"3.00\"/>Hello there\n</window>\n",
            hello,
        ),
        // "HELLO", popped on.
        (
            "Movie.scc",
            "Scenarist_SCC V1.0\n\n00:00:01:00\t9420 9420 94ae 94ae 9452 9452 97a2 97a2 \
             c845 4c4c 4f80 942c 942c 8080 8080 942f 942f\n",
            "HELLO",
        ),
        (
            "Movie.stl",
            "$FontName = Arial\n00:00:01:00 , 00:00:03:00 , Hello there\n",
            hello,
        ),
        (
            "Movie.webvtt",
            "WEBVTT\n\n00:00:01.000 --> 00:00:03.000\nHello there\n",
            hello,
        ),
    ];
    let mut beside: Vec<_> = files.iter().map(|(name, text, _)| (*name, *text)).collect();
    beside.push(("Movie.mkv", ""));
    let folder = folder_of("each-format", &beside);
    let found = find(&folder.join("Movie.mkv"));
    let names: Vec<_> = found
        .iter()
        .map(|found| found.path.file_name().unwrap().to_str().unwrap())
        .collect();
    let expected: Vec<_> = files.iter().map(|(name, _, _)| *name).collect();
    assert_eq!(names, expected);
    for (found, (name, _, words)) in found.iter().zip(files) {
        let [track] = &found.tracks().unwrap()[..] else {
            panic!("{name}: not one track");
        };
        let stream = track.file.as_ref().unwrap().stream;
        let shown = played(&found.path, stream, &Video::default());
        assert_eq!(
            shown.first(),
            Some(&(1.0, words.to_owned())),
            "{name}: {shown:?}"
        );
    }
}

/// A SAMI file's header, setting out `classes`.
fn sami_with(classes: &str, body: &str) -> String {
    format!(
        "<SAMI>\n<HEAD>\n<STYLE TYPE=\"text/css\">\n<!--\nP {{ margin-left: 8pt; }}\n\
         {classes}-->\n</STYLE>\n</HEAD>\n<BODY>\n{body}</BODY>\n</SAMI>\n"
    )
}

/// What the SAMI file at `path` shows of `class`, or of all its classes,
/// and when, on a timeline half a second in: each cue's text, or none
/// where it clears.
fn synced(path: &Path, class: Option<&str>) -> Vec<(f64, Option<String>)> {
    let (decoder, mut file) =
        SubtitleFile::open((path, 0), 0, &Video::default(), &AtomicBool::new(false)).unwrap();
    let mut decoder = decoder.showing(class.map(str::to_owned));
    let mut cues = Vec::new();
    while let Some(due) = file.next(f64::INFINITY) {
        let Some(cue) = cue_of(due, &mut decoder, 0.5) else {
            continue;
        };
        // Each till the next of its class.
        assert_eq!(cue.end, None);
        let text = cue.content.map(|content| content.texts[0].text.clone());
        cues.push((cue.start, text));
    }
    cues
}

#[test]
fn a_sami_files_languages_are_tracks_of_their_own_each_showing_its_own() {
    let classes = ".KRCC { Name: Korean; lang: ko-KR; SAMIType: CC; }\n\
                   .ENCC { Name: English captions; lang: en-US; SAMIType: CC; }\n";
    let body = "<SYNC Start=1000><P Class=KRCC>안녕<P Class=ENCC>Hello &amp; <i>hi</i>\n\
                <SYNC Start=2000><P Class=ENCC>&nbsp;\n\
                <SYNC Start=3000><P Class=KRCC>&nbsp;<P Class=ENCC>Bye\n";
    let one = ".ENCC { Name: English; lang: en-US; }\n";
    let folder = folder_of(
        "sami-languages",
        &[
            ("Movie.smi", &sami_with(classes, body)),
            ("One.smi", &sami_with(one, body)),
        ],
    );
    let path = folder.join("Movie.smi");
    let found = |path: &Path| {
        let found = Found {
            path: path.to_owned(),
            naming: Naming::default(),
        };
        found
            .tracks()
            .unwrap()
            .into_iter()
            .map(|track| (track.index, track.language, track.title, track.class))
            .collect::<Vec<_>>()
    };
    let some = |text: &str| Some(text.to_owned());
    // A class's name that's its language's says nothing more.
    assert_eq!(
        found(&path),
        [
            (0, some("ko-KR"), None, some("KRCC")),
            (0, some("en-US"), some("English captions"), some("ENCC")),
        ]
    );
    // One class is the file's one track.
    assert_eq!(
        found(&folder.join("One.smi")),
        [(0, None, some("One.smi"), None)]
    );
    // Each shows till the next SYNC of its class.
    assert_eq!(
        synced(&path, Some("KRCC")),
        [(0.5, some("안녕")), (2.5, None)]
    );
    assert_eq!(
        synced(&path, Some("ENCC")),
        [(0.5, some("Hello & hi")), (1.5, None), (2.5, some("Bye"))]
    );
    // All of them, as FFmpeg joins them, a SYNC any of which clears
    // clearing.
    assert_eq!(
        synced(&path, None),
        [(0.5, some("안녕\nHello & hi")), (1.5, None), (2.5, None)]
    );
}

#[test]
fn microdvd_without_a_frame_rate_is_timed_in_the_videos_frames() {
    let folder = folder_of(
        "microdvd-frames",
        &[
            // FFmpeg takes a file for MicroDVD by its first three lines.
            (
                "frames.sub",
                "{50}{75}One\n{100}{125}Two\n{150}{175}Three\n",
            ),
            ("own.sub", "{1}{1}20.000\n{50}{75}One\n{100}{125}Two\n"),
        ],
    );
    let at = |name: &str, frame_rate| {
        let video = Video {
            frame_rate,
            ..Video::default()
        };
        let (start, _) = played(&folder.join(name), 0, &video)[0];
        (start * 1000.0).round() / 1000.0
    };
    assert_eq!(at("frames.sub", Some(25.0)), 2.0);
    assert_eq!(at("frames.sub", Some(30_000.0 / 1001.0)), 1.668);
    // FFmpeg's guess without a video's.
    assert_eq!(at("frames.sub", None), 2.085);
    assert_eq!(at("own.sub", Some(25.0)), 2.5);
}

#[test]
fn a_ttml_file_is_a_track_in_the_language_it_says_playing_its_cues() {
    let ttml = "<?xml version='1.0' encoding='UTF-8'?>\n\
                <tt xmlns='http://www.w3.org/ns/ttml' xml:lang='de'><body>\
                <p begin='1s' end='2s'>Hallo</p><p begin='3s' end='4s'>Welt</p>\
                </body></tt>";
    let dfxp = "<tt xmlns='http://www.w3.org/2006/10/ttaf1'><body/></tt>";
    let folder = folder_of(
        "ttml",
        &[
            ("Movie.mkv", ""),
            ("Movie.ttml", ttml),
            ("Movie.en.DFXP", dfxp),
            ("Movie.fr.ttml", "not TTML"),
        ],
    );
    let path = folder.join("Movie.ttml");
    let mut listed: Vec<_> = tracks(&folder.join("Movie.mkv"))
        .into_iter()
        .map(|track| {
            let text = track.is_text();
            let name = track
                .file
                .map(|file| file.path.strip_prefix(&folder).unwrap().to_owned());
            (name, track.codec, track.language, track.title, text)
        })
        .collect();
    listed.sort();
    let track = |name: &str, language: &str| {
        let language = Some(language.to_owned());
        (
            Some(PathBuf::from(name)),
            "ttml".to_owned(),
            language,
            None,
            true,
        )
    };
    assert_eq!(
        listed,
        [track("Movie.en.DFXP", "en"), track("Movie.ttml", "de")]
    );
    // Its cues, as the crate reads them.
    let video = Video::default();
    assert_eq!(
        played(&path, 0, &video),
        [(1.0, "Hallo".to_owned()), (3.0, "Welt".to_owned())]
    );
    let (mut decoder, mut file) =
        SubtitleFile::open((&path, 0), 0, &video, &AtomicBool::new(false)).unwrap();
    let mut next = |until| {
        let cue = cue_of(file.next(until)?, &mut decoder, 0.0)?;
        Some((cue.start, cue.end))
    };
    assert_eq!(next(0.5), None);
    assert_eq!(next(1.0), Some((1.0, Some(2.0))));
    assert_eq!(next(f64::INFINITY), Some((3.0, Some(4.0))));
    assert_eq!(next(f64::INFINITY), None);
    // A seek goes back to those starting a little before it.
    file.seek(32.0);
    assert_eq!(
        file.next(f64::INFINITY)
            .and_then(|due| cue_of(due, &mut decoder, 0.0))
            .map(|cue| cue.start),
        Some(3.0)
    );
    file.seek(33.5);
    assert!(file.next(f64::INFINITY).is_none());
    // One that isn't TTML isn't read.
    let opened = SubtitleFile::open(
        (&folder.join("Movie.fr.ttml"), 0),
        0,
        &video,
        &AtomicBool::new(false),
    );
    assert!(opened.is_err());
}

#[test]
fn a_webvtt_file_is_read_whole_its_blocks_ending_at_arrows_too() {
    // No blank lines between its cues: one cue to FFmpeg, the others'
    // lines its text.
    let vtt = "WEBVTT\nNOTE\na note\nSTYLE\n::cue(#loud) { color: red }\n\n\
               loud\n00:00:01.000 --> 00:00:03.000 line:0\n<v One>First\n\
               00:00:01.000 --> 00:00:02.000\nSecond\n00:00:00.500 --> 00:00:01.000\nEarlier";
    let folder = folder_of("webvtt-whole", &[("Movie.mkv", ""), ("Movie.vtt", vtt)]);
    let video = Video::default();
    let path = folder.join("Movie.vtt");
    assert_eq!(
        played(&path, 0, &video),
        [
            (0.5, "Earlier".to_owned()),
            (1.0, "First".to_owned()),
            (1.0, "Second".to_owned()),
        ]
    );
    let cues = cues_in(&path, 0, &video);
    let first = &cues[1].content.as_ref().unwrap().texts[0];
    assert_eq!(first.spans[0].color, Some(0xFF_00_00));
    assert!(first.cue_box.is_some());
    assert_eq!((cues[1].start, cues[1].end), (1.0, Some(3.0)));
}
