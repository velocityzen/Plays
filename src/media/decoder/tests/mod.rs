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
fn closed_while_looking_for_subtitle_files_it_waits_for_them_no_longer() {
    use std::sync::atomic::AtomicBool;
    use std::sync::mpsc::sync_channel;
    use std::time::{Duration, Instant};

    // A search that never ends, as on a share that's stopped answering.
    let (_searching, looking) = sync_channel::<Vec<u8>>(1);
    let stopped = AtomicBool::new(false);
    thread::scope(|scope| {
        let stopped = &stopped;
        let waiting = scope.spawn(move || {
            let began = Instant::now();
            (
                super::found(&looking, || stopped.load(Ordering::Relaxed)),
                began,
            )
        });
        thread::sleep(Duration::from_millis(200));
        assert!(!waiting.is_finished(), "it waits while it's open");
        stopped.store(true, Ordering::Relaxed);
        let (found, began) = waiting.join().unwrap();
        assert!(found.is_err());
        assert!(
            began.elapsed() < Duration::from_secs(1),
            "{:?}",
            began.elapsed()
        );
    });
    // What's found comes, and a search that failed finds nothing.
    let (searching, looking) = sync_channel(1);
    searching.send(vec![1]).unwrap();
    assert_eq!(super::found(&looking, || true).unwrap(), Some(vec![1]));
    drop(searching);
    assert_eq!(super::found(&looking, || false).unwrap(), None);
}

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

const OPTIONS: DecodeOptions = DecodeOptions {
    max_short_side: None,
    hardware: false,
    live_recording: 0,
};

#[test]
fn a_files_own_webvtt_track_looks_as_its_movie_says() {
    let folder = files::test_folder("decoders-moov");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("webvtt.mp4");
    let header = "WEBVTT\n\nSTYLE\n::cue { color: red }\n";
    let samples = [(500, &[(None, None, "Hi")][..])];
    fs::write(&path, subtitles::testing::webvtt_mp4(header, &samples)).unwrap();
    let mut input = ffmpeg_safe::input_file(&path).unwrap();
    let (_, packet) = input.packets().next().unwrap();
    // FFmpeg keeps no header of it: a stream's own is read from the file
    // it's in, where it's one.
    let colors = |source: &Source| {
        let decoders = Decoders::new(&input, OPTIONS, source);
        let mut decoder = decoders.open_subtitles(0).unwrap();
        let mut colors = Vec::new();
        decoder.decode(&packet, 0.0, |cue| {
            let texts = cue.content.iter().flat_map(|content| &content.texts);
            colors.extend(texts.map(|text| text.spans[0].color));
        });
        colors
    };
    assert_eq!(colors(&Source::File(path.clone())), [Some(0xFF_0000)]);
    let url = Source::Url(format!("file://{}", path.display()));
    assert_eq!(colors(&url), [None]);
}

#[test]
fn a_seek_drops_the_captions_held() {
    let (_, packets, mut decoder) = decoding();
    let input = ffmpeg_safe::input_file(&captioned()).unwrap();
    let mut decoders = Decoders::new(&input, OPTIONS, &Source::File(captioned()));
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
