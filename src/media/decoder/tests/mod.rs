use std::fs;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use ffmpeg::Rational;
use ffmpeg_next as ffmpeg;

use super::captions::VideoCaptions;
use super::captions::tests::{HOLDING, captioned, decoding, read};
use super::{DecodeOptions, Decoders, StreamInfo, open_input};
use crate::files;
use crate::media::source::Source;

#[test]
fn a_playlist_on_disk_reaches_no_network() {
    ffmpeg_next::init().unwrap();
    // Each connection counted and cut off, so one fails rather than waits.
    let listening = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listening.local_addr().unwrap().port();
    let connected = Arc::new(AtomicUsize::new(0));
    let counting = Arc::clone(&connected);
    thread::spawn(move || {
        for stream in listening.incoming() {
            counting.fetch_add(1, Ordering::SeqCst);
            drop(stream);
        }
    });
    let folder = std::env::temp_dir().join(format!("plays-network-{}", std::process::id()));
    let folder = files::gone_as_test_ends(folder);
    fs::create_dir_all(&folder).unwrap();
    let list = folder.join("list.m3u8");
    let segment = format!("http://127.0.0.1:{port}/segment.ts");
    fs::write(
        &list,
        format!("#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:10,\n{segment}\n#EXT-X-ENDLIST\n"),
    )
    .unwrap();
    assert!(open_input(&Source::File(list), None, || false).is_err());
    assert_eq!(connected.load(Ordering::SeqCst), 0);
}

#[test]
fn a_video_is_wide_by_its_size_and_its_pixels_shape_or_where_unknown() {
    let input = ffmpeg_safe::input_file(&captioned()).unwrap();
    let mut stream = StreamInfo::of(&input.stream(0).unwrap());
    // 160×120.
    assert!(!stream.wide());
    stream.aspect = Some(Rational::new(16, 9));
    assert!(stream.wide());
    stream.aspect = None;
    stream.parameters = ffmpeg::codec::Parameters::new();
    assert!(stream.wide());
}

#[test]
fn a_seek_drops_the_captions_held() {
    let (_, packets, mut decoder) = decoding();
    let input = ffmpeg_safe::input_file(&captioned()).unwrap();
    let options = DecodeOptions {
        max_short_side: None,
        hardware: false,
    };
    let mut decoders = Decoders::new(&input, options);
    decoders.captions = VideoCaptions::of(&decoders.streams[0]);
    let captions = decoders.captions.as_mut().unwrap();
    for packet in &packets[..HOLDING] {
        read(captions, packet, Some(&mut decoder), |_| {});
    }
    decoders.reset(0.0);
    let mut given = 0;
    let captions = decoders.captions.as_mut().unwrap();
    captions.finish(Some(&mut decoder), 0.0, |_| given += 1);
    assert_eq!(given, 0);
}
