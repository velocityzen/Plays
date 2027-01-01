use std::fs;
use std::sync::Arc;

use parking_lot::{Condvar, Mutex};

use super::Decoders;
use crate::added;
use crate::clock::Time;
use crate::decoder::captions::VideoCaptions;
use crate::decoder::captions::tests::{HOLDING, captioned, decoding, read};
use crate::decoder::demux::{Demuxer, FILE_READ_AHEAD, Next, PacketQueue, Packets};
use crate::decoder::video::VideoDecoder;
use crate::decoder::{DecodeOptions, Session, Shared, VideoFrame};
use crate::frame_cache::Place;
use crate::picture::Picture;
use crate::source::Source;
use crate::testing::fixture;
use crate::tracks::TrackKind;

/// In software, at the video's own size.
fn options() -> DecodeOptions {
    crate::decoder::tests::decoding(None, false)
}

#[test]
fn a_files_own_webvtt_track_looks_as_its_movie_says() {
    let folder = crate::testing::test_folder("decoders-moov");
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
        let decoders = Decoders::new(&input, options(), source, Place::of_its_own());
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
fn a_file_named_with_a_letter_beyond_ascii_opens() {
    // As many bytes long as a DVD title set's VOB's name, which is looked
    // for to read its palette from beside it, its fourth and fifth one
    // letter.
    let folder = crate::testing::test_folder("decoders-named");
    fs::create_dir_all(&folder).unwrap();
    let path = folder.join("Café 01.mp4");
    fs::copy(fixture("clip.mp4"), &path).unwrap();
    let input = ffmpeg_safe::input_file(&path).unwrap();
    let decoders = Decoders::new(&input, options(), &Source::File(path), Place::of_its_own());
    assert!(!decoders.streams.is_empty());
    assert_eq!(decoders.palette, None);
}

#[test]
fn a_seek_drops_the_captions_held() {
    let (_, packets, mut decoder) = decoding();
    let input = ffmpeg_safe::input_file(&captioned()).unwrap();
    let mut decoders = Decoders::new(
        &input,
        options(),
        &Source::File(captioned()),
        Place::of_its_own(),
    );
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

#[test]
fn a_files_sound_playing_leaves_the_videos_own_unread() {
    let clip = fixture("clip.mp4");
    let input = ffmpeg_safe::input_file(&clip).unwrap();
    let mut decoders = Decoders::new(&input, options(), &Source::File(clip), Place::of_its_own());
    let mut tracks = added::tracks(&fixture("tone.m4a"), TrackKind::Audio, None).unwrap();
    let index = decoders.streams.len();
    tracks[0].index = index;
    decoders.add(&tracks);
    let shared = Arc::new(Shared::new(Some(48_000), 1.0));
    let own = input
        .streams()
        .find(|stream| stream.parameters().medium() == ffmpeg_next::media::Type::Audio)
        .unwrap();
    let demuxer = Demuxer {
        packets: Mutex::new(Packets {
            audio: Some(PacketQueue::new(own.index(), 1.0 / 48_000.0)),
            ..Packets::new(0)
        }),
        wake: Condvar::new(),
        limits: FILE_READ_AHEAD,
        shared: shared.clone(),
        publishes: true,
    };
    let session = Session {
        shared: &shared,
        name: "clip.mp4",
        serial: 0,
        seek_target: None,
        seek_frame: None,
        settled: true,
        scrub: false,
        live: false,
        start_offset: None,
        captions_wait: false,
        leads: false,
        converts_apart: false,
    };

    decoders.switch(
        TrackKind::Audio,
        Some(index),
        0,
        &demuxer,
        &shared,
        &session,
    );
    assert_eq!(decoders.selected(TrackKind::Audio), Some(index));
    assert!(decoders.sound_file.is_some(), "read from its file");
    assert!(
        demuxer.packets.lock().audio.is_none(),
        "the video's own sound is left unread, not queued for nothing"
    );
}

/// A frame at `pts` of a pixel.
pub(in crate::decoder) fn frame_at(pts: f64) -> VideoFrame {
    let pixel = image::RgbaImage::new(1, 1);
    let picture = Picture::Image(Arc::new(gpui::RenderImage::new(vec![image::Frame::new(
        pixel,
    )])));
    VideoFrame {
        pts,
        timestamp: None,
        serial: 0,
        picture,
        second_field: false,
        lead: false,
    }
}

/// Decoders for `clip`, decoding its picture as pick 3 of its track, and
/// what they're read from: its first 40 packets read ahead, and two frames
/// queued.
pub(in crate::decoder) fn playing(clip: &Source) -> (Decoders, Demuxer, Arc<Shared>) {
    playing_on(clip, &Time::System)
}

/// As `playing`, on `time`.
pub(in crate::decoder) fn playing_on(
    clip: &Source,
    time: &Time,
) -> (Decoders, Demuxer, Arc<Shared>) {
    let shared = Arc::new(Shared::on(None, 1.0, time.clone()));
    playing_as(clip, shared, Place::of_its_own())
}

/// As `playing`, for the player `shared` says, its frames kept in `place`.
pub(in crate::decoder) fn playing_as(
    clip: &Source,
    shared: Arc<Shared>,
    place: Place,
) -> (Decoders, Demuxer, Arc<Shared>) {
    let Source::File(path) = clip else {
        panic!("a file");
    };
    let mut input = ffmpeg_safe::input_file(path).unwrap();
    let mut decoders = Decoders::new(&input, options(), clip, place);
    let video = VideoDecoder::new(&decoders.streams[0], None, false).unwrap();
    let queue = decoders.video_queue(&video);
    decoders.video = Some(video);
    decoders.keep_video(3);
    let demuxer = Demuxer {
        packets: Mutex::new(Packets {
            video: queue,
            audio: Some(PacketQueue::new(1, 1.0 / 48_000.0)),
            ..Packets::new(0)
        }),
        wake: Condvar::new(),
        limits: FILE_READ_AHEAD,
        shared: shared.clone(),
        publishes: true,
    };
    for (_, packet) in input.packets().take(40) {
        demuxer.packets.lock().read(packet);
    }
    shared.queue([0.0, 0.04].map(frame_at));
    (decoders, demuxer, shared)
}

#[test]
fn resting_it_lets_go_of_the_video_decoder_and_the_packets_read_for_it_but_not_the_frames_queued() {
    let (mut decoders, demuxer, shared) = playing(&Source::File(fixture("clip.mp4")));
    let read = demuxer.packets.lock().bytes;
    assert!(decoders.may_rest());
    decoders.rest(&demuxer);
    assert!(decoders.rests());
    assert!(decoders.video.is_none());
    let packets = demuxer.packets.lock();
    assert!(packets.video.is_none(), "no video read ahead");
    assert!(packets.audio.is_some(), "its sound's read still");
    assert!(
        (1..read).contains(&packets.bytes),
        "{} of {read} bytes",
        packets.bytes
    );
    drop(packets);
    assert_eq!(shared.frames().map(|frames| frames.len()), Some(2));

    // Woken, it decodes the same track as the same pick, read from the
    // next seek.
    decoders.wake(&demuxer, &shared).unwrap();
    assert!(!decoders.rests());
    let video = decoders.video.as_ref().unwrap();
    assert_eq!((video.index, video.pick), (0, 3));
    assert!(video.keeping.is_some(), "keeping its frames while paused");
    assert!(demuxer.packets.lock().video.is_some());
    // Woken again, it's as it was.
    decoders.wake(&demuxer, &shared).unwrap();
    assert_eq!(decoders.video.as_ref().map(|video| video.pick), Some(3));
}

#[test]
fn a_stream_or_sound_alone_never_rests() {
    let clip = fixture("clip.mp4");
    let input = ffmpeg_safe::input_file(&clip).unwrap();
    let stream = Source::Url(format!("file://{}", clip.display()));
    let (mut decoders, demuxer, _) = playing(&Source::File(clip));
    let url = Decoders::new(&input, options(), &stream, Place::of_its_own());
    assert!(!url.may_rest(), "a stream may not read back");

    decoders.video = None;
    assert!(!decoders.may_rest(), "sound alone");
    decoders.rest(&demuxer);
    assert!(!decoders.rests());
    assert!(
        demuxer.packets.lock().video.is_some(),
        "its packets are read still"
    );
}

#[test]
fn picking_a_video_track_while_it_rests_wakes_it() {
    let (mut decoders, demuxer, shared) = playing(&Source::File(fixture("clip.mp4")));
    decoders.rest(&demuxer);
    let session = Session {
        shared: &shared,
        name: "clip.mp4",
        serial: 0,
        seek_target: None,
        seek_frame: None,
        settled: true,
        scrub: false,
        live: false,
        start_offset: None,
        captions_wait: false,
        leads: false,
        converts_apart: false,
    };
    decoders.switch(TrackKind::Video, Some(0), 4, &demuxer, &shared, &session);
    assert!(!decoders.rests());
    assert_eq!(decoders.video.as_ref().map(|video| video.pick), Some(4));
    // Nothing more to wake.
    decoders.wake(&demuxer, &shared).unwrap();
    assert_eq!(decoders.video.as_ref().map(|video| video.pick), Some(4));
}

#[test]
fn woken_on_it_reads_its_packets_again_from_the_keyframe_and_decodes_past_the_frames_queued() {
    let (mut decoders, demuxer, shared) = playing(&Source::File(fixture("clip.mp4")));
    let session = Session {
        shared: &shared,
        name: "clip.mp4",
        serial: 0,
        seek_target: None,
        seek_frame: None,
        settled: true,
        scrub: false,
        live: false,
        start_offset: None,
        captions_wait: false,
        leads: false,
        converts_apart: false,
    };
    let video = decoders.video.as_mut().unwrap();
    while let Next::Packet(packet) = demuxer.pop(TrackKind::Video, 0) {
        video.decode(&packet, &session);
    }
    let decoded_to = video.position().unwrap();
    assert!(decoded_to > 0.0);
    let queued = shared.frames().map(|frames| frames.len());
    let sound = demuxer.packets.lock().audio.as_ref().unwrap().len();
    decoders.rest(&demuxer);
    decoders.wake_on(&demuxer, &shared, 0.04, 0.5).unwrap();
    assert!(!decoders.rests());
    let video = decoders.video.as_ref().unwrap();
    assert_eq!((video.index, video.pick), (0, 3));
    assert_eq!(video.skip_to, Some(decoded_to), "those queued aren't again");
    let packets = demuxer.packets.lock();
    let target = ((decoded_to + 0.5) * 1_000_000.0) as i64;
    assert_eq!(packets.rewind, Some(target), "on the file's timeline");
    assert!(packets.video.as_ref().is_some_and(|q| q.len() == 0));
    assert_eq!(packets.audio.as_ref().unwrap().len(), sound);
    drop(packets);
    assert_eq!(shared.frames().map(|frames| frames.len()), queued);
    // Awake, there's nothing to wake.
    decoders.wake_on(&demuxer, &shared, 1.0, 0.0).unwrap();
    assert_eq!(demuxer.packets.lock().rewind, Some(target));
}

#[test]
fn woken_on_having_decoded_nothing_it_reads_again_from_the_frame_shown() {
    let (mut decoders, demuxer, shared) = playing(&Source::File(fixture("clip.mp4")));
    decoders.rest(&demuxer);
    decoders.wake_on(&demuxer, &shared, 0.04, 0.5).unwrap();
    assert_eq!(decoders.video.as_ref().unwrap().skip_to, None);
    assert_eq!(demuxer.packets.lock().rewind, Some(540_000));
}
