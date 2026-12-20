//! HLS streams opened on Apple's stream in `ignore/`, over HTTP and on
//! disk.

use std::path::{Path, PathBuf};

use ffmpeg_next as ffmpeg;
use ffmpeg_next::media::Type;

use super::{open_file, open_input};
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
    let input = open_input(&Source::File(folder.join("master.m3u8")), None, || false).unwrap();
    assert_eq!(input.format().name(), "hls");
    assert_eq!(pictures(input), (768, 900), "30 s at 30 frames a second");
}

#[test]
fn a_version_on_disk_that_will_not_open_leaves_it_to_the_next() {
    let Some(apple) = apple() else { return };
    let folder = on_disk(&apple, "next", &["v4/prog_index.m3u8"]);
    let input = open_input(&Source::File(folder.join("master.m3u8")), None, || false).unwrap();
    assert_eq!(pictures(input), (480, 900));
}

#[test]
fn a_stream_with_no_version_that_opens_says_why_each_would_not() {
    let Some(apple) = apple() else { return };
    let left_out = ["v4/prog_index.m3u8", "v2/prog_index.m3u8"];
    let folder = on_disk(&apple, "none", &left_out);
    let source = Source::File(folder.join("master.m3u8"));
    let why = match open_input(&source, None, || false) {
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
    let input = open_input(&Source::Url(url), None, || false).unwrap();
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
