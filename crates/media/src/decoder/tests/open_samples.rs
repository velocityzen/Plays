//! HLS streams opened on Apple's stream in `ignore/`, over HTTP and on
//! disk.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ffmpeg_next as ffmpeg;
use ffmpeg_next::media::Type;

use super::{Place, open_again, open_file, open_input};
use crate::certificates::Certificates;
use crate::decoder::Downloads;
use crate::source::Source;
use crate::testing::{self, http};

/// Apple's fragmented MP4 stream, `hls/apple-bipbop-fmp4` in `ignore`:
/// 30 s, as `v4`, 768 by 432, and `v2`, 480 by 270, with sound in `a1`
/// and subtitles in `s1`.
fn apple() -> Option<PathBuf> {
    let master = testing::ignored("hls/apple-bipbop-fmp4/master.m3u8")?;
    ffmpeg::init().unwrap();
    Some(master.parent()?.to_path_buf())
}

/// A copy of Apple's stream, in a folder of the test's own named with a
/// space, but `left_out` of it.
fn on_disk(apple: &Path, name: &str, left_out: &[&str]) -> PathBuf {
    let folder = testing::test_folder(&format!("apple {name}"));
    copy(apple, &folder);
    for file in left_out {
        std::fs::remove_file(folder.join(file)).unwrap();
    }
    folder
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let path = entry.path();
        if path.is_dir() {
            copy(&path, &to.join(entry.file_name()));
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}

/// The width of what `input` shows, and how many pictures it holds, read
/// to its end.
fn pictures(mut input: ffmpeg::format::context::Input) -> (u32, usize) {
    let video = input.streams().best(Type::Video).unwrap();
    let index = video.index();
    let context = ffmpeg::codec::context::Context::from_parameters(video.parameters()).unwrap();
    let width = context.decoder().video().unwrap().width();
    let count = (input.packets())
        .filter(|(stream, _)| stream.index() == index)
        .count();
    (width, count)
}

#[test]
fn an_hls_stream_on_disk_opens_in_its_best_version_and_reads_to_its_end() {
    let Some(apple) = apple() else { return };
    let folder = on_disk(&apple, "whole", &[]);
    let input = open_input(
        &Source::File(folder.join("master.m3u8")),
        &Certificates::default(),
        None,
        || false,
    )
    .unwrap();
    assert_eq!(input.format().name(), "hls");
    assert_eq!(pictures(input), (768, 900), "30 s at 30 frames a second");
}

#[test]
fn a_version_on_disk_that_will_not_open_leaves_it_to_the_next() {
    let Some(apple) = apple() else { return };
    let folder = on_disk(&apple, "next", &["v4/prog_index.m3u8"]);
    let input = open_input(
        &Source::File(folder.join("master.m3u8")),
        &Certificates::default(),
        None,
        || false,
    )
    .unwrap();
    assert_eq!(pictures(input), (480, 900));
}

#[test]
fn a_stream_with_no_version_that_opens_says_why_each_would_not() {
    let Some(apple) = apple() else { return };
    let left_out = ["v4/prog_index.m3u8", "v2/prog_index.m3u8"];
    let folder = on_disk(&apple, "none", &left_out);
    let source = Source::File(folder.join("master.m3u8"));
    let why = match open_input(&source, &Certificates::default(), None, || false) {
        Ok(_) => panic!("it opened"),
        Err(err) => format!("{err:#}"),
    };
    assert!(why.starts_with("no version of "), "{why}");
    for version in ["v4/prog_index.m3u8", "v2/prog_index.m3u8"] {
        assert!(why.contains(version), "{version}: {why}");
    }
}

#[test]
fn each_playlist_of_a_stream_over_http_is_read_once_by_plays_and_none_by_ffmpeg() {
    let Some(apple) = apple() else { return };
    let (server, asked) = http::serve_noting(apple.parent().unwrap().to_path_buf(), None);
    let url = format!("http://{server}/apple-bipbop-fmp4/master.m3u8");
    let input = open_input(&Source::Url(url), &Certificates::default(), None, || false).unwrap();
    assert_eq!(pictures(input), (768, 900));
    let asked = asked.lock().unwrap().clone();
    let times = |path: &str| asked.iter().filter(|asked| asked.ends_with(path)).count();
    for playlist in ["/master.m3u8", "/v4/prog_index.m3u8", "/a1/prog_index.m3u8"] {
        assert_eq!(times(playlist), 1, "{playlist}: {asked:?}");
    }
    assert_eq!(times("/v2/prog_index.m3u8"), 0, "one version alone");
}

/// A file is opened whole as Plays opens what it plays: an HLS playlist
/// read by Plays, even one FFmpeg's reader can't follow, any other file
/// by FFmpeg as before.
#[test]
fn a_file_opened_whole_is_read_as_plays_reads_it() {
    let Some(defined) = testing::defined_hls("open apple sound", "a1", "main") else {
        return;
    };
    assert!(
        ffmpeg_safe::input_file(&defined).is_err(),
        "FFmpeg follows it"
    );
    let mut input = open_file(&defined, ffmpeg::Dictionary::new()).unwrap();
    let sound = input.streams().best(Type::Audio).unwrap().index();
    let packets = (input.packets())
        .filter(|(stream, _)| stream.index() == sound)
        .count();
    assert!(packets > 1000, "30 s of AAC: {packets}");

    let clip = open_file(&testing::fixture("tone.m4a"), ffmpeg::Dictionary::new()).unwrap();
    assert_eq!(clip.format().name(), "mov,mp4,m4a,3gp,3g2,mj2");
    std::fs::remove_file(defined.with_file_name("main.mp4")).unwrap();
    let missing = open_file(&defined, ffmpeg::Dictionary::new()).map(|_| ());
    assert!(missing.is_err(), "its sound is gone");
}

/// Apple's MPEG-TS stream, `hls/apple-bipbop-ts` in `ignore`: 30 s, as
/// `gear1` and `gear2`, each of three segments in files of their own.
fn apple_ts() -> Option<PathBuf> {
    let master = testing::ignored("hls/apple-bipbop-ts/master.m3u8")?;
    ffmpeg::init().unwrap();
    Some(master.parent()?.to_path_buf())
}

/// The packets of `input`: each one's stream, and when it's decoded and
/// shows.
fn packets(mut input: ffmpeg::format::context::Input) -> Vec<(usize, Option<i64>, Option<i64>)> {
    (input.packets())
        .map(|(stream, packet)| (stream.index(), packet.dts(), packet.pts()))
        .collect()
}

/// How many times `asked` has a path ending with each of `paths`.
fn times<const N: usize>(asked: &http::Asked, paths: [&str; N]) -> [usize; N] {
    let asked = asked.lock().unwrap();
    paths.map(|path| asked.iter().filter(|asked| asked.ends_with(path)).count())
}

fn from(picture: f64, sound: f64) -> Option<Place> {
    Some(Place { picture, sound })
}

#[test]
fn a_stream_opened_again_downloads_none_of_its_segments_again() {
    let Some(apple) = apple_ts() else { return };
    let (server, asked) = http::serve_noting(apple, None);
    let source = Source::Url(format!("http://{server}/master.m3u8"));
    let downloads = Arc::new(Downloads::default());
    let segments = [
        "2/fileSequence0.ts",
        "2/fileSequence1.ts",
        "2/fileSequence2.ts",
    ];
    let whole = packets(open_input(&source, &Certificates::default(), None, || false).unwrap());
    assert_eq!(times(&asked, segments), [1; 3], "as Plays opens it");
    for _ in 0..2 {
        let again = open_again(&source, &Certificates::default(), None, &downloads, || {
            false
        })
        .unwrap();
        assert!(!again.placed);
        assert!(packets(again.input) == whole);
        assert_eq!(times(&asked, segments), [2; 3], "once more for all of them");
    }
    // Its playlists are read each time, as its addresses can change.
    assert_eq!(times(&asked, ["2/prog_index.m3u8"]), [3]);
    // Another's downloads are its own.
    let other = Arc::new(Downloads::default());
    drop(packets(
        open_again(&source, &Certificates::default(), None, &other, || false)
            .unwrap()
            .input,
    ));
    assert_eq!(times(&asked, segments), [3; 3]);
}

#[test]
fn a_stream_opened_at_a_segment_downloads_none_before_it() {
    let Some(apple) = apple_ts() else { return };
    let (server, asked) = http::serve_noting(apple, None);
    let source = Source::Url(format!("http://{server}/master.m3u8"));
    let downloads = Arc::new(Downloads::default());
    let segments = [
        "2/fileSequence0.ts",
        "2/fileSequence1.ts",
        "2/fileSequence2.ts",
    ];
    for (at, first, expected) in [(25.0, 29.8, [0, 0, 1]), (12.0, 19.8, [0, 1, 1])] {
        let opened = open_again(
            &source,
            &Certificates::default(),
            from(at, at),
            &downloads,
            || false,
        )
        .unwrap();
        assert!(opened.placed);
        let time_base = f64::from(opened.input.stream(0).unwrap().time_base());
        let packets = packets(opened.input);
        let starts = packets[0].1.unwrap() as f64 * time_base;
        assert!((starts - first).abs() < 0.3, "from {at}: at {starts}");
        assert_eq!(times(&asked, segments), expected, "from {at}");
    }
    // Past its end it's read from its last, and before its start from it.
    for (at, expected) in [(99.0, [0, 1, 1]), (-1.0, [1, 1, 1])] {
        let opened = open_again(
            &source,
            &Certificates::default(),
            from(at, at),
            &downloads,
            || false,
        )
        .unwrap();
        assert!(opened.placed);
        assert!(!packets(opened.input).is_empty());
        assert_eq!(times(&asked, segments), expected, "from {at}");
    }
}

/// Sound in segments of its own is read from where that's said, the picture
/// from its own place.
#[test]
fn a_streams_sound_is_opened_at_its_own_place() {
    let Some(apple) = apple() else { return };
    let source = Source::Url(format!("http://{}/master.m3u8", http::serve(apple, None)));
    let downloads = Arc::new(Downloads::default());
    let opened = open_again(
        &source,
        &Certificates::default(),
        from(18.0, 11.0),
        &downloads,
        || false,
    )
    .unwrap();
    assert!(opened.placed);
    let first = |medium: Type| {
        let stream = opened.input.streams().best(medium).unwrap();
        (stream.index(), f64::from(stream.time_base()))
    };
    let (video, sound) = (first(Type::Video), first(Type::Audio));
    let packets = packets(opened.input);
    let starts = |(index, time_base): (usize, f64)| {
        let first = packets.iter().find(|(stream, ..)| *stream == index);
        first.unwrap().2.unwrap() as f64 * time_base
    };
    assert!((starts(video) - 28.033).abs() < 0.01, "{}", starts(video));
    assert!((starts(sound) - 16.0).abs() < 0.1, "{}", starts(sound));
}

/// `folder` served, its playlists as `made` makes them of what they hold,
/// and a stream there.
fn altered(folder: PathBuf, made: fn(&str) -> String) -> Source {
    let files = folder.clone();
    let server: SocketAddr = http::serve_made(folder, move |path| {
        let playlist = path.ends_with("prog_index.m3u8");
        let text = std::fs::read_to_string(files.join(path.trim_start_matches('/')));
        text.ok()
            .filter(|_| playlist)
            .map(|text| made(&text).into_bytes())
    });
    Source::Url(format!("http://{server}/master.m3u8"))
}

/// Where a stream's segments start is said as its playlist lists them, and
/// whether they start with keyframes as that or its master playlist does.
#[test]
fn a_stream_opened_says_where_its_segments_start() {
    let (Some(ts), Some(fmp4)) = (apple_ts(), apple()) else {
        return;
    };
    let listed = |source: &Source| {
        let opened = open_again(
            source,
            &Certificates::default(),
            None,
            &Arc::default(),
            || false,
        )
        .unwrap();
        opened.listed
    };
    let starts = [0.0, 9.97667, 2.0 * 9.97667];
    let found = listed(&altered(ts.clone(), str::to_owned)).unwrap();
    assert_eq!(found.starts, starts);
    assert!(!found.independent, "it doesn't say so");
    let said = listed(&altered(ts.clone(), |text| {
        text.replace("#EXTM3U", "#EXTM3U\n#EXT-X-INDEPENDENT-SEGMENTS")
    }));
    assert!(said.unwrap().independent, "as its playlist says");
    let said = listed(&altered(fmp4, |text| {
        text.replace("#EXT-X-INDEPENDENT-SEGMENTS\n", "")
    }));
    let said = said.unwrap();
    assert_eq!(said.starts, [0.0, 6.0, 12.0, 18.0, 24.0]);
    assert!(said.independent, "as its master playlist says");

    // Its times may not run on.
    for tag in ["#EXT-X-DISCONTINUITY", "#EXT-X-GAP"] {
        let broken: fn(&str) -> String = if tag.ends_with("GAP") {
            |text| text.replacen("fileSequence1.ts", "#EXT-X-GAP\nfileSequence1.ts", 1)
        } else {
            |text| {
                let on = "#EXT-X-DISCONTINUITY\nfileSequence1.ts";
                text.replacen("fileSequence1.ts", on, 1)
            }
        };
        assert_eq!(listed(&altered(ts.clone(), broken)), None, "{tag}");
    }
}

/// A live stream is opened where it is now, whatever place is asked for,
/// and none of it is kept; nor is what isn't an HLS stream.
#[test]
fn what_does_not_end_or_is_no_stream_of_segments_is_opened_as_it_is() {
    let Some(apple) = apple_ts() else { return };
    let downloads = Arc::new(Downloads::default());
    let live = altered(apple, |text| text.replace("#EXT-X-ENDLIST", ""));
    let starts = [None, from(1.0, 1.0), from(12.0, 12.0), from(25.0, 25.0)].map(|from| {
        let mut live =
            open_again(&live, &Certificates::default(), from, &downloads, || false).unwrap();
        assert!(!live.placed);
        assert_eq!(live.listed, None);
        live.input.packets().next().unwrap().1.dts()
    });
    assert_eq!(starts, [starts[0]; 4]);

    let fixtures = testing::root().join("tests/fixtures");
    let server = http::serve(fixtures.clone(), None);
    let url = Source::Url(format!("http://{server}/clip.mp4"));
    for source in [url, Source::File(fixtures.join("clip.mp4"))] {
        let opened = open_again(
            &source,
            &Certificates::default(),
            from(1.0, 1.0),
            &downloads,
            || false,
        )
        .unwrap();
        assert!(!opened.placed);
        assert_eq!(opened.listed, None);
        assert!(!packets(opened.input).is_empty());
    }
    assert!(downloads.is_empty());
}

/// One on disk is opened at a segment too, and none of it kept in memory.
#[test]
fn a_stream_on_disk_is_opened_at_a_segment_and_not_kept() {
    let Some(apple) = apple_ts() else { return };
    let source = Source::File(apple.join("master.m3u8"));
    let downloads = Arc::new(Downloads::default());
    let opened = open_again(
        &source,
        &Certificates::default(),
        from(25.0, 25.0),
        &downloads,
        || false,
    )
    .unwrap();
    assert!(opened.placed);
    let time_base = f64::from(opened.input.stream(0).unwrap().time_base());
    let starts = packets(opened.input)[0].1.unwrap() as f64 * time_base;
    assert!((starts - 29.8).abs() < 0.3, "{starts}");
    assert!(downloads.is_empty());
}

#[test]
fn a_stream_told_to_stop_is_not_opened_again() {
    let Some(apple) = apple_ts() else { return };
    let source = altered(apple, str::to_owned);
    assert!(
        open_again(
            &source,
            &Certificates::default(),
            None,
            &Arc::default(),
            || true
        )
        .is_err()
    );
}
