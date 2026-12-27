use super::*;
use subtitles::testing::{pgs, webvtt_mkv, webvtt_mp4};

use crate::subtitles::tests::cue_of;

fn naming(middle: &str) -> Naming {
    Naming::parse(middle.as_bytes())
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
    let dir = crate::testing::test_folder("find-external");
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

/// As Linux gives them, any bytes: a name goes with a video's of the same
/// bytes, but for the case of ASCII's letters, and no other.
#[test]
fn names_are_matched_by_their_bytes() {
    let said = |name: &'static [u8], stem: &[u8]| {
        let (base, extension) = split_extension(name)?;
        Some((middle(base, Some(stem))?, extension))
    };
    assert_eq!(said(b"clip\xff.srt", b"clip\xff"), Some((&b""[..], "srt")));
    assert_eq!(
        said(b"CLIP\xff.en.ASS", b"clip\xff"),
        Some((&b"en"[..], "ass"))
    );
    assert_eq!(
        said(b"clip.caf\xe9.srt", b"clip"),
        Some((&b"caf\xe9"[..], "srt"))
    );
    for another in [
        &b"clip\xfe.srt"[..],
        b"clip.srt",
        b"clip\xff2.srt",
        "clip\u{fffd}.srt".as_bytes(),
        // Of a character the video's name has the start of.
        b"clip\xff\xa9.srt",
    ] {
        assert_eq!(said(another, b"clip\xff"), None, "{another:?}");
    }
    for other in [
        &b"clip\xff.nfo"[..],
        b"clip\xff.sr\xff",
        b"clip\xff",
        b".srt",
    ] {
        assert_eq!(split_extension(other), None, "{other:?}");
    }

    let forced = Naming::parse(b"en.caf\xe9.forced");
    assert_eq!(forced.language.as_deref(), Some("en"));
    assert_eq!(forced.title.as_deref(), Some("caf\u{fffd}"));
    assert!(forced.forced);
}

/// `name`, bytes that needn't be UTF-8, as a path: macOS's own disks
/// refuse one that isn't.
#[cfg(target_os = "linux")]
fn odd(name: &[u8]) -> &Path {
    Path::new(std::ffi::OsStr::from_bytes(name))
}

/// The files `find` finds for the video `name` in `dir`, by their paths
/// there, and what their names say.
#[cfg(target_os = "linux")]
fn found_for(dir: &Path, name: &[u8]) -> Vec<(PathBuf, Naming)> {
    find(&dir.join(odd(name)))
        .into_iter()
        .map(|found| {
            let path = found.path.strip_prefix(dir).unwrap();
            (path.to_owned(), found.naming)
        })
        .collect()
}

#[cfg(target_os = "linux")]
#[test]
fn finds_files_for_a_video_whose_name_isnt_utf8() {
    let dir = crate::testing::test_folder("find-odd-video");
    fs::create_dir_all(dir.join(odd(b"Subs/CLIP\xff"))).unwrap();
    fs::create_dir_all(dir.join(odd(b"Subs/clip\xfe"))).unwrap();
    let names: [&[u8]; 14] = [
        b"clip\xff.mp4",
        b"clip\xff.srt",
        b"CLIP\xff.en.forced.ASS",
        b"clip\xff.de.idx",
        b"clip\xff.de.sub",
        b"Subs/clip\xff.es.vtt",
        b"Subs/CLIP\xff/2_English.srt",
        // Other videos', their names alike but for such bytes.
        b"clip.mp4",
        b"clip.srt",
        b"clip\xfe.srt",
        b"clip\xff2.srt",
        "clip\u{fffd}.srt".as_bytes(),
        b"Subs/clip\xfe.srt",
        b"Subs/clip\xfe/English.srt",
    ];
    for name in names {
        fs::write(dir.join(odd(name)), "").unwrap();
    }
    let found = found_for(&dir, b"clip\xff.mp4");
    let paths: Vec<&Path> = found.iter().map(|(path, _)| path.as_path()).collect();
    assert_eq!(
        paths,
        [
            odd(b"clip\xff.de.idx"),
            odd(b"CLIP\xff.en.forced.ASS"),
            odd(b"clip\xff.srt"),
            odd(b"Subs/clip\xff.es.vtt"),
            odd(b"Subs/CLIP\xff/2_English.srt"),
        ]
    );
    assert_eq!(found[1].1.language.as_deref(), Some("en"));
    assert!(found[1].1.forced);
    assert_eq!(found[2].1, Naming::default());

    let beside: Vec<PathBuf> = (found_for(&dir, b"clip.mp4").into_iter())
        .map(|(path, _)| path)
        .collect();
    assert_eq!(beside, [Path::new("clip.srt")]);
}

/// Subtitle files of names that aren't UTF-8, for a video whose name is.
#[cfg(target_os = "linux")]
#[test]
fn finds_files_whose_own_names_arent_utf8() {
    let dir = crate::testing::test_folder("find-odd-subtitles");
    fs::create_dir_all(dir.join("Subs/Movie")).unwrap();
    let names: [&[u8]; 8] = [
        b"Movie.mkv",
        // "Рус" in Windows-1251.
        b"Movie.\xd0\xf3\xf1.srt",
        b"Movie\xff.srt",
        // An index with the bitmaps it's for, their names' letters in
        // another case, and one whose bitmaps have another's name.
        b"Subs/Movie/a\xff.idx",
        b"Subs/Movie/A\xff.sub",
        b"Subs/Movie/b\xfe.idx",
        b"Subs/Movie/b\xff.sub",
        b"Subs/Movie/c\xff.nfo",
    ];
    for name in names {
        fs::write(dir.join(odd(name)), "").unwrap();
    }
    let found = found_for(&dir, b"Movie.mkv");
    let paths: Vec<&Path> = found.iter().map(|(path, _)| path.as_path()).collect();
    assert_eq!(
        paths,
        [
            odd(b"Movie.\xd0\xf3\xf1.srt"),
            odd(b"Subs/Movie/a\xff.idx"),
            odd(b"Subs/Movie/b\xfe.idx"),
            odd(b"Subs/Movie/b\xff.sub"),
        ]
    );
    let title = "\u{fffd}".repeat(3);
    assert_eq!(found[0].1.title.as_deref(), Some(title.as_str()));
}

/// On a share far away each look at a file is a trip: only those named
/// for the video, or its folders, are looked at, and the folder's listing
/// says what each is. Only a link is looked at again, to follow it.
#[cfg(unix)]
#[test]
fn only_entries_named_for_it_are_looked_at_and_only_links_again() {
    use std::os::unix::fs::symlink;
    let dir = crate::testing::test_folder("find-looked-at");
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
    let mut followed: Vec<PathBuf> = crate::source::FOLLOWED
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
    let dir = crate::testing::test_folder("encodings");
    fs::create_dir_all(&dir).unwrap();
    let utf8 = dir.join("utf8.srt");
    fs::write(&utf8, "1\n00:00:01,000 --> 00:00:02,000\nПривет, мир\n").unwrap();
    assert_eq!(text_encoding(&utf8), None);
    let (cp1251, _, _) = encoding_rs::WINDOWS_1251
        .encode("1\n00:00:01,000 --> 00:00:02,000\nПривет, как дела? Это субтитры.\n");
    let path = dir.join("cp1251.srt");
    fs::write(&path, &cp1251).unwrap();
    assert_eq!(text_encoding(&path), Some("windows-1251"));
    let utf16 = dir.join("utf16.srt");
    fs::write(&utf16, b"\xff\xfe1\0\n\0\x1f\x04").unwrap();
    assert_eq!(text_encoding(&utf16), None);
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

/// A file with an old-encoded name likely holds text in the same
/// encoding.
#[cfg(target_os = "linux")]
#[test]
fn tells_the_text_encoding_of_a_file_whose_name_isnt_utf8() {
    let dir = crate::testing::test_folder("odd-name-encodings");
    fs::create_dir_all(&dir).unwrap();
    let line = "Привет, как дела? Это субтитры.";
    let text = format!("1\n00:00:01,000 --> 00:00:02,000\n{line}\n");
    let (cp1251, _, _) = encoding_rs::WINDOWS_1251.encode(&text);
    // "Фильм" in Windows-1251.
    let path = dir.join(odd(b"\xd4\xe8\xeb\xfc\xec.srt"));
    fs::write(&path, &cp1251).unwrap();
    assert_eq!(text_encoding(&path), Some("windows-1251"));
    let (mut decoder, mut file) =
        SubtitleFile::open((&path, 0), 0, &Video::default(), &AtomicBool::new(false)).unwrap();
    let cue = cue_of(file.next(f64::INFINITY).unwrap(), &mut decoder, 0.0).unwrap();
    assert_eq!(cue.content.unwrap().texts[0].text, line);

    // None to tell of text in UTF-8, nor of bitmaps.
    let utf8 = dir.join(odd(b"utf8\xff.srt"));
    fs::write(&utf8, &text).unwrap();
    assert_eq!(text_encoding(&utf8), None);
    let bitmaps = dir.join(odd(b"disc\xff.sup"));
    fs::write(&bitmaps, &cp1251).unwrap();
    assert_eq!(text_encoding(&bitmaps), None);
}

/// A folder of the test's own, `test`, holding `files`, each named and
/// what it holds.
fn folder_of(test: &str, files: &[(&str, &str)]) -> PathBuf {
    let folder = crate::testing::test_folder(test);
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
pub(super) fn cues_in(path: &Path, stream: usize, video: &Video) -> Vec<Cue> {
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
pub(super) fn played(path: &Path, stream: usize, video: &Video) -> Vec<(f64, String)> {
    let cues = cues_in(path, stream, video);
    let texts = cues.iter().flat_map(|cue| {
        let texts = cue.content.iter().flat_map(|content| &content.texts);
        texts.map(|text| (cue.start, text.text.clone()))
    });
    texts.collect()
}

/// When each cue starts, in whole milliseconds, and how many pictures it
/// shows.
pub(super) fn pictures(cues: &[Cue]) -> Vec<(i64, usize)> {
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
    let folder = crate::testing::test_folder("sup-order");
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
    let mks = crate::testing::made::made_from(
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
fn a_files_subtitle_streams_are_its_tracks_each_playing_its_own() {
    let srt = |text| format!("1\n00:00:01,000 --> 00:00:02,000\n{text}\n");
    let (english, french) = (srt("Hello"), srt("Bonjour"));
    let path = crate::testing::made::made_from(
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
    let folder = crate::testing::test_folder("demuxed");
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
    let ttml = crate::testing::made::made_from(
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
fn a_webvtt_tracks_style_may_name_a_font_in_any_script() {
    let folder = crate::testing::test_folder("scripts");
    fs::create_dir_all(&folder).unwrap();
    let header = "WEBVTT\n\nSTYLE\n::cue { font-family: 游ゴシック }\n";
    let mkv = folder.join("webvtt.mkv");
    fs::write(&mkv, webvtt_mkv(header, &[(500, 500, "Hi", None)])).unwrap();
    let probe = crate::probe::Probe::of(&crate::Source::File(mkv.clone()));
    assert!(probe.is_ok(), "{:?}", probe.err());
    let cues = cues_in(&mkv, 0, &Video::default());
    let texts = cues
        .iter()
        .flat_map(|cue| &cue.content)
        .flat_map(|content| &content.texts);
    let fonts: Vec<&str> = texts
        .flat_map(|text| text.fonts.iter())
        .map(|font| &**font)
        .collect();
    assert_eq!(fonts, ["游ゴシック"]);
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
    let mut decoder = decoder.with_class(class.map(str::to_owned));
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

/// A long TTML file's language is found from its start alone, and one
/// longer than subtitle files are is listed, but not read, said why.
#[test]
fn a_long_ttml_files_language_is_found_from_its_start_and_one_too_long_isnt_read() {
    let ttml = |language: &str, cues: usize| {
        let cues: String = (1..=cues)
            .map(|at| format!("<p begin='{at}s' end='{at}.5s'>Hallo</p>"))
            .collect();
        format!(
            "<tt xmlns='http://www.w3.org/ns/ttml' xml:lang='{language}'><body>{cues}</body></tt>"
        )
    };
    let long = ttml("de", 4096);
    assert!(long.len() as u64 > subtitles::file::START_BYTES);
    let folder = folder_of(
        "ttml-long",
        &[
            ("Movie.mkv", ""),
            ("Movie.ttml", &long),
            ("Movie.fr.ttml", &ttml("fr", 1)),
        ],
    );
    // Written no further, as a file of nothing but its length.
    let too_long = folder.join("Movie.fr.ttml");
    let file = fs::OpenOptions::new().write(true).open(&too_long).unwrap();
    file.set_len(subtitles::file::MAX_BYTES + 1).unwrap();
    drop(file);
    let mut languages: Vec<_> = tracks(&folder.join("Movie.mkv"))
        .into_iter()
        .map(|track| track.language)
        .collect();
    languages.sort();
    assert_eq!(languages, [Some("de".to_owned()), Some("fr".to_owned())]);
    let video = Video::default();
    assert_eq!(played(&folder.join("Movie.ttml"), 0, &video).len(), 4096);
    let opened = SubtitleFile::open((&too_long, 0), 0, &video, &AtomicBool::new(false));
    let refused = format!("{:#}", opened.err().expect("refused"));
    assert!(refused.contains("it's longer than 64 MB"), "{refused}");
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

/// Each line's start and end, to the millisecond.
fn lines_of(path: &Path, stream: usize, start: f64) -> Result<Vec<(i64, i64)>> {
    let stop = AtomicBool::new(false);
    let ms = |seconds: f64| (seconds * 1000.0).round() as i64;
    let read = lines((path, stream), &Video::default(), start, &stop)?;
    Ok(read
        .into_iter()
        .map(|(from, to)| (ms(from), ms(to)))
        .collect())
}

#[test]
fn reads_a_tracks_lines_whole_from_where_the_media_starts() {
    let fixtures = crate::testing::fixtures();
    let both = [(200, 1000), (1200, 1900)];
    assert_eq!(lines_of(&fixtures.join("clip.srt"), 0, 0.0).unwrap(), both);
    let video = fixtures.join("clip-subs.mkv");
    assert_eq!(lines_of(&video, 2, 0.0).unwrap(), both);
    // Its media half a second into it.
    assert_eq!(
        lines_of(&video, 2, 0.5).unwrap(),
        [(-300, 500), (700, 1400)]
    );
    // Pictures that show till the next, the last as long as it says.
    let pictures = lines_of(&fixtures.join("clip-dvdsub.mkv"), 2, 0.0).unwrap();
    assert_eq!(pictures.first().map(|line| line.0), Some(200));
    assert_eq!(pictures.len(), 2, "{pictures:?}");
}

#[test]
fn turns_down_lines_it_cant_read_or_that_are_no_longer_wanted() {
    let fixtures = crate::testing::fixtures();
    let video = fixtures.join("clip-subs.mkv");
    for (path, stream) in [(&video, 1), (&video, 7), (&fixtures.join("none.srt"), 0)] {
        assert!(lines_of(path, stream, 0.0).is_err(), "{path:?} {stream}");
    }
    let stop = AtomicBool::new(true);
    assert!(lines((&video, 2), &Video::default(), 0.0, &stop).is_err());
}

/// Hold the file at `path` at a gate the test opens, among `gates`.
fn held_at(
    gates: &std::sync::Mutex<Vec<(PathBuf, Arc<crate::testing::Gate>)>>,
    path: PathBuf,
) -> Arc<crate::testing::Gate> {
    let gate = Arc::new(crate::testing::Gate::default());
    gates.lock().unwrap().push((path, gate.clone()));
    gate
}

const HELD_CUE: &str = "1\n00:00:00,500 --> 00:00:01,500\nHeld\n";

#[test]
fn a_file_a_test_holds_shut_opens_once_let_be_and_others_at_once() {
    let folder = folder_of(
        "held-shut",
        &[("held.srt", HELD_CUE), ("free.srt", HELD_CUE)],
    );
    let found = |name: &str| Found {
        path: folder.join(name),
        naming: Naming::default(),
    };
    let gate = held_at(&hooks::HELD, folder.join("held.srt"));
    assert_eq!(found("free.srt").tracks().unwrap().len(), 1);
    assert_eq!(gate.reached(), 0, "another's not held");
    std::thread::scope(|scope| {
        let opening = scope.spawn(|| found("held.srt").tracks());
        gate.wait_reached(1);
        assert!(!opening.is_finished(), "held shut");
        gate.open();
        assert_eq!(opening.join().unwrap().unwrap().len(), 1);
    });
}

#[test]
fn a_file_a_test_holds_unread_is_read_once_let_be_and_others_at_once() {
    let folder = folder_of(
        "held-unread",
        &[("held.srt", HELD_CUE), ("free.srt", HELD_CUE)],
    );
    let read = |name: &str| {
        let path = folder.join(name);
        let stop = AtomicBool::new(false);
        SubtitleFile::open((&path, 0), 0, &Video::default(), &stop).map(|_| ())
    };
    let gate = held_at(&hooks::HELD_UNREAD, folder.join("held.srt"));
    // Opened as `tracks` opens it, it's not held.
    let held = Found {
        path: folder.join("held.srt"),
        naming: Naming::default(),
    };
    assert_eq!(held.tracks().unwrap().len(), 1);
    read("free.srt").unwrap();
    assert_eq!(gate.reached(), 0, "another's not held");
    std::thread::scope(|scope| {
        let reading = scope.spawn(|| read("held.srt"));
        gate.wait_reached(1);
        assert!(!reading.is_finished(), "held unread");
        gate.open();
        reading.join().unwrap().unwrap();
    });
}

/// Without a test's hooks, a subtitle file is opened and read at once,
/// whatever a test holds.
#[test]
fn without_a_tests_hooks_subtitle_files_open_and_read_at_once() {
    use test_hooks::Unhooked;

    let path = folder_of("held-unhooked", &[]).join("held.srt");
    let shut = held_at(&hooks::HELD, path.clone());
    let unread = held_at(&hooks::HELD_UNREAD, path.clone());
    <Unhooked as Hooks>::opening(&path);
    <Unhooked as Hooks>::reading(&path);
    assert_eq!((shut.reached(), unread.reached()), (0, 0));
}

/// Without a test's hooks, a thread opening a subtitle file for a search
/// does none of its work: no gate holds it. A test's does the work of the
/// thread that started it, which a gate it comes to holds.
#[test]
fn a_tests_thread_opening_a_subtitle_file_does_the_work_of_its_search() {
    use crate::testing::{Gate, Work};
    use test_hooks::Unhooked;

    let work = Work::started();
    work.set_current();
    let unhooked = <Unhooked as Hooks>::carried();
    let hooked = <hooks::Hooked as Hooks>::carried();
    let gate = Gate::default();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            unhooked();
            assert!(Work::current().is_none(), "no work without a test's hooks");
        });
        scope.spawn(|| {
            hooked();
            gate.pass();
        });
        gate.wait_reached(1);
        assert!(work.settled(), "held at a gate as it opens the file");
        gate.open();
    });
    assert!(!work.settled(), "at work");
}

/// A subtitle file whose name isn't UTF-8, as Linux may have one, added to
/// a video: macOS's own disks refuse such a name.
#[cfg(target_os = "linux")]
#[test]
fn a_subtitle_file_whose_name_isnt_utf8_is_added() {
    use std::os::unix::ffi::OsStrExt as _;
    let folder = crate::testing::test_folder("odd-name-subtitles");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join(std::ffi::OsStr::from_bytes(b"clip\xff.srt"));
    fs::write(&path, "1\n00:00:00,000 --> 00:00:01,000\nHello\n").unwrap();
    let tracks = added(&path, None).unwrap();
    let files: Vec<_> = (tracks.iter())
        .filter_map(|track| Some(track.file.as_ref()?.path.as_path()))
        .collect();
    assert_eq!(files, [path.as_path()]);
}
