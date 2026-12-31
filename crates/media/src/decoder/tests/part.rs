use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;
use crate::testing::http::Unsized;
use crate::testing::{ffmpeg, fixture, http, made, stream_media, test_folder};

/// The length of a picture of the stream, in seconds.
const FRAME: f64 = 0.04;

fn never() -> bool {
    false
}

/// Where the part of the stream at `path` of the server at `addr` is read.
fn at(addr: std::net::SocketAddr, path: &str) -> PartSource {
    let source = Source::parse_url(&format!("http://{addr}/{path}")).unwrap();
    let info = MediaInfo {
        has_video: true,
        video_track: Some(0),
        ..MediaInfo::default()
    };
    PartSource::streamed(source, Certificates::default(), &info, 0.0)
}

/// The folder of an HLS stream with segments of a second, and only those
/// numbered `kept` there.
fn segments(test: &str, kept: &[usize]) -> PathBuf {
    let made = stream_media().join("hls");
    let folder = test_folder(test);
    fs::create_dir_all(&folder).unwrap();
    for playlist in ["vod.m3u8", "live.m3u8"] {
        fs::copy(made.join(playlist), folder.join(playlist)).unwrap();
    }
    for number in kept {
        let segment = format!("segment{number}.ts");
        fs::copy(made.join(&segment), folder.join(&segment)).unwrap();
    }
    folder
}

/// When the first picture of the stream shows, on its timeline.
fn first() -> f64 {
    let mut part = at(http::serve(stream_media(), None), "hls/vod.m3u8")
        .open(never)
        .unwrap();
    part.seek(0.0, 0.0).unwrap();
    shown(&mut part, 1)[0]
}

/// When the next `count` pictures show, from a keyframe, in seconds. Fewer at
/// the end.
fn shown(part: &mut Part, count: usize) -> Vec<f64> {
    let video = part.video().unwrap();
    let time_base = f64::from(part.streams()[video].time_base);
    let mut shown = Vec::new();
    while shown.len() < count {
        let Some(packet) = part.read().unwrap() else {
            break;
        };
        if packet.stream() == video && (packet.is_key() || !shown.is_empty()) {
            shown.push(packet.pts().unwrap() as f64 * time_base);
        }
    }
    shown
}

/// The error that a part ends with.
fn breaks_off(part: &mut Part) -> String {
    loop {
        match part.read() {
            Ok(Some(_)) => {}
            Ok(None) => panic!("it came whole"),
            Err(why) => return why.to_string(),
        }
    }
}

fn assert_whole(shown: &[f64], from: f64, count: usize) {
    assert_eq!(shown.len(), count);
    for (index, time) in shown.iter().enumerate() {
        let due = from + index as f64 * FRAME;
        assert!((time - due).abs() < 0.001, "{time}, not {due}");
    }
}

#[test]
fn a_part_of_a_stream_starts_at_a_keyframe_and_has_every_picture() {
    let (start, addr) = (first(), http::serve(stream_media(), None));
    // FFmpeg goes to the keyframe before in HLS, and to any packet in MPEG-TS.
    for (path, from) in [("hls/vod.m3u8", 2.0), ("stream.ts", 3.0)] {
        let mut part = at(addr, path).open(never).unwrap();
        part.seek(start + 2.5, start + 3.0).unwrap();
        let left = ((4.0 - from) / FRAME).round() as usize;
        assert_whole(&shown(&mut part, usize::MAX), start + from, left);
    }
}

#[test]
fn a_server_that_sends_no_ranges_sends_a_part_too() {
    let addr = http::serve_once(fixture("clip-ip.mkv"), 1.0);
    let mut part = at(addr, "clip-ip.mkv").open(never).unwrap();
    part.seek(1.5, 1.8).unwrap();
    assert_whole(&shown(&mut part, usize::MAX), 1.0, 25);
}

#[test]
fn a_piece_that_does_not_come_is_never_passed_over() {
    let folder = segments("part-missing", &[0, 1, 3]);
    let mut part = at(http::serve(folder, None), "vod.m3u8")
        .open(never)
        .unwrap();
    part.seek(0.0, 0.0).unwrap();
    let why = breaks_off(&mut part);
    assert!(
        why.starts_with("a piece of the stream didn't come"),
        "{why}"
    );
}

/// FFmpeg goes on without a key, and what it reads then is noise.
#[test]
fn a_key_that_does_not_come_is_a_missing_piece() {
    let folder = test_folder("part-key");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("key.bin"), [7; 16]).unwrap();
    let key = folder.join("key.bin");
    let told = format!("key.bin\n{}\n", key.display());
    fs::write(folder.join("key.txt"), told).unwrap();
    let made = ffmpeg()
        .args(["-loglevel", "error", "-i"])
        .arg(stream_media().join("stream.ts"))
        .args(["-c", "copy", "-f", "hls", "-hls_time", "1"])
        .args(["-hls_playlist_type", "vod", "-hls_key_info_file"])
        .args([folder.join("key.txt"), folder.join("whole.m3u8")])
        .status();
    assert!(made.unwrap().success());
    let addr = http::serve(folder.clone(), None);
    let mut part = at(addr, "whole.m3u8").open(never).unwrap();
    part.seek(0.0, 0.0).unwrap();
    assert_whole(&shown(&mut part, usize::MAX), first(), 100);

    // From its third segment on, it has another key.
    let whole = fs::read_to_string(folder.join("whole.m3u8")).unwrap();
    let line = whole.lines().find(|line| line.starts_with("#EXT-X-KEY"));
    let other = line.unwrap().replace("key.bin", "gone.bin");
    let (start, end) = whole.split_once("whole1.ts\n").unwrap();
    let list = format!("{start}whole1.ts\n{other}\n{end}");
    fs::write(folder.join("rekeyed.m3u8"), list).unwrap();
    let mut part = at(addr, "rekeyed.m3u8").open(never).unwrap();
    part.seek(0.0, 0.0).unwrap();
    let why = breaks_off(&mut part);
    assert!(
        why.starts_with("a piece of the stream didn't come"),
        "{why}"
    );
}

#[test]
fn a_stream_that_breaks_off_says_so() {
    let clip = fixture("clip.mp4");
    // Its index is at the front, as a server has it.
    let args = ["-c", "copy", "-movflags", "+faststart"];
    let args = [&["-i", clip.to_str().unwrap()][..], &args].concat();
    let front = made::media("part-front.mp4", &args);
    let mut part = at(http::serve_once(front, 0.7), "clip.mp4")
        .open(never)
        .unwrap();
    part.seek(0.0, 0.0).unwrap();
    let why = breaks_off(&mut part);
    assert!(why.starts_with("the stream broke off"), "{why}");
}

/// Nothing tells it from one that ended.
#[test]
fn a_file_of_no_length_is_read_to_where_its_server_ends_it() {
    let folder = fixture("clip-ip.mkv").parent().unwrap().to_owned();
    for ends in [Unsized::Chunked, Unsized::Closed] {
        for ranges in [false, true] {
            let (addr, _) = http::serve_unsized(folder.clone(), ends, ranges);
            let mut part = at(addr, "clip-ip.mkv").open(never).unwrap();
            part.seek(0.0, 0.0).unwrap();
            let pictures = shown(&mut part, usize::MAX);
            assert_whole(&pictures, 0.0, 50);
        }
    }
}

#[test]
fn a_live_stream_is_read_from_what_its_server_keeps() {
    let folder = segments("part-live", &[0, 1, 2, 3]);
    let addr = http::serve(folder.clone(), None);
    let start = first();
    let mut part = at(addr, "live.m3u8").open(never).unwrap();
    part.seek(start + 1.5, start + 1.5).unwrap();
    assert_whole(&shown(&mut part, 60), start + 1.0, 60);

    // The server gave the first two segments up.
    let list = "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:2\n\
                #EXTINF:1.0,\nsegment2.ts\n#EXTINF:1.0,\nsegment3.ts\n";
    fs::write(folder.join("live.m3u8"), list).unwrap();
    let mut part = at(addr, "live.m3u8").open(never).unwrap();
    part.seek(start + 1.5, start + 2.5).unwrap();
    assert_whole(&shown(&mut part, 25), start + 2.0, 25);
    let why = part.seek(start + 0.5, start + 1.5).unwrap_err().to_string();
    assert_eq!(why, "the server no longer has the start of this part");
}

#[test]
fn a_part_that_is_stopped_or_refused_does_not_open() {
    let addr = http::serve(stream_media(), None);
    let stop = Arc::new(AtomicBool::new(true));
    let stopped = move || stop.load(Ordering::Relaxed);
    for path in ["hls/vod.m3u8", "stream.ts"] {
        assert!(at(addr, path).open(stopped.clone()).is_err(), "{path}");
    }
    assert!(at(addr, "gone.ts").open(never).is_err());
}
