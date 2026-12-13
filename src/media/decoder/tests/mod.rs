use std::sync::Arc;

use ffmpeg::Rational;
use ffmpeg_next as ffmpeg;
use parking_lot::{Condvar, Mutex};

use super::captions::tests::captioned;
use super::decoders::Decoders;
use super::decoders::tests::{frame_at, playing};
use super::demux::{Demuxer, FILE_READ_AHEAD, Packets};
use super::video::VideoDecoder;
use super::{
    DecodeOptions, MediaInfo, Rest, Seek, SeekMode, Session, Shared, StreamInfo, decode_video,
    seek_to, waits,
};
use crate::media::player::{Player, PlayerOptions};
use crate::media::source::Source;
use crate::media::tests::{options, wait_until};
use crate::testing::fixture;

const OPTIONS: DecodeOptions = DecodeOptions {
    max_short_side: None,
    hardware: false,
    live_recording: 0,
};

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

/// A scrub while the one before is decoding its way to its frame waits
/// for that frame, taking its number for it and for what's read: so a drag
/// faster than frames decode shows some. Far ahead, behind, and a little
/// ahead, where decoding on would move where that one goes; not once that
/// frame is there, the end reached, for a seek's decoding, before the
/// scrub's landed, while the demuxer seeks, or with no picture.
#[test]
fn a_scrub_waits_for_the_one_decoding_to_its_frame() {
    let clip = fixture("clip.mp4");
    let input = ffmpeg_safe::input_file(&clip).unwrap();
    let mut decoders = Decoders::new(&input, OPTIONS, &Source::File(clip));
    let picture = StreamInfo::of(&input.streams().best(ffmpeg::media::Type::Video).unwrap());
    decoders.video = Some(VideoDecoder::new(&picture, None, false).unwrap());
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.reset_queues(shared.serial());
    let demuxer = Demuxer {
        packets: Mutex::new(Packets::new(shared.serial())),
        wake: Condvar::new(),
        limits: FILE_READ_AHEAD,
        shared: shared.clone(),
        publishes: false,
    };
    // Decoding its way to 19 s.
    let mut session = Session {
        shared: &shared,
        name: "clip.mp4",
        serial: shared.serial(),
        seek_target: Some(19.0),
        settled: true,
        scrub: true,
        start_offset: None,
        captions_wait: false,
        leads: false,
        converts_apart: false,
    };

    for time in [25.0, 3.0, 19.5] {
        let serial = shared.new_serial();
        assert!(shared.frames().is_none(), "queued for the scrub before");
        assert!(waits(&mut session, &decoders, &demuxer, serial), "{time}");
        assert_eq!(session.serial, serial);
        assert_eq!(demuxer.packets.lock().serial, serial);
        assert!(
            shared.frames().is_some(),
            "{time}: its frame is the new one's"
        );
    }

    let serial = shared.new_serial();
    let none_waits = |session: &mut Session, decoders: &Decoders, why: &str| {
        assert!(!waits(session, decoders, &demuxer, serial), "{why}");
        assert_ne!(session.serial, serial, "{why}");
        assert_ne!(demuxer.packets.lock().serial, serial, "{why}");
    };
    let video = decoders.video.as_mut().unwrap();
    video.reached = true;
    none_waits(&mut session, &decoders, "its frame there");
    let video = decoders.video.as_mut().unwrap();
    video.reached = false;
    video.finished = true;
    none_waits(&mut session, &decoders, "the end reached");
    decoders.video.as_mut().unwrap().finished = false;
    session.scrub = false;
    none_waits(&mut session, &decoders, "a seek's decoding");
    session.scrub = true;
    session.settled = false;
    none_waits(&mut session, &decoders, "not landed");
    session.settled = true;
    demuxer.packets.lock().seek = Some(Seek {
        target: 0,
        serial: session.serial,
        mode: SeekMode::Scrub,
    });
    none_waits(&mut session, &decoders, "the demuxer seeking");
    demuxer.packets.lock().seek = None;
    decoders.video = None;
    none_waits(&mut session, &decoders, "no picture");
    decoders.video = Some(VideoDecoder::new(&picture, None, false).unwrap());
    assert!(
        waits(&mut session, &decoders, &demuxer, serial),
        "and again"
    );
}

/// The session of a player `playing` set up, landed, its media known,
/// its packets read for the seek it's at.
fn landed<'a>(shared: &'a Arc<Shared>, demuxer: &Demuxer) -> Session<'a> {
    shared.set_info(MediaInfo::default());
    demuxer.packets.lock().serial = shared.serial();
    Session {
        shared,
        name: "clip.mp4",
        serial: shared.serial(),
        seek_target: None,
        settled: true,
        scrub: false,
        start_offset: None,
        captions_wait: false,
        leads: false,
        converts_apart: false,
    }
}

#[test]
fn woken_on_it_decodes_past_the_frames_queued_however_full_the_queue_then_waits_for_room() {
    let (mut decoders, demuxer, shared) = playing(&Source::File(fixture("clip.mp4")));
    let most = decoders.video.as_ref().unwrap().max_queued_frames();
    shared.queue((2..most).map(|frame| frame_at(frame as f64 * 0.04)));
    assert_eq!(shared.queued_frames(), most);
    let mut session = landed(&shared, &demuxer);
    assert!(
        !decode_video(&mut session, &mut decoders, &demuxer),
        "no room"
    );

    // Woken on, paused, as the pointer reaches the controls.
    decoders.video.as_mut().unwrap().skip_to = Some(0.12);
    let mut decoded = 0;
    while decoders.video.as_ref().unwrap().skip_to.is_some() {
        assert!(
            decode_video(&mut session, &mut decoders, &demuxer),
            "waits for room after {decoded} packets"
        );
        decoded += 1;
    }
    assert_eq!(shared.queued_frames(), most + 1, "the frame after them");
    assert!(
        !decode_video(&mut session, &mut decoders, &demuxer),
        "past them"
    );
}

#[test]
fn it_never_rests_while_its_clock_runs() {
    let (mut decoders, demuxer, shared) = playing(&Source::File(fixture("clip.mp4")));
    let mut session = landed(&shared, &demuxer);
    shared.queue(std::iter::empty());
    while decode_video(&mut session, &mut decoders, &demuxer) {}
    assert!(shared.queued_until().is_some_and(|until| until > 0.2));
    shared.rest_after(
        std::time::Duration::ZERO,
        std::time::Duration::from_secs(60),
    );
    let mut rest = Rest::default();
    let rests = |rest: &mut Rest, decoders: &mut Decoders| {
        (0..5).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(2));
            rest.note(false, decoders, &demuxer, &shared);
            decoders.rests()
        })
    };
    shared.clock().start();
    assert!(!rests(&mut rest, &mut decoders), "rested playing");
    shared.clock().pause();
    assert!(rests(&mut rest, &mut decoders), "paused, it rests");
}

/// A scrub's decoders, as `a_scrub_waits_for_the_one_decoding_to_its_frame`
/// sets them up, the frames of the scrub under way made into pictures
/// apart, each taking 200 ms at least.
fn scrubbing_apart(shared: &Arc<Shared>) -> (Decoders, Demuxer) {
    let clip = fixture("clip.mp4");
    let input = ffmpeg_safe::input_file(&clip).unwrap();
    let mut decoders = Decoders::new(&input, OPTIONS, &Source::File(clip));
    let picture = StreamInfo::of(&input.streams().best(ffmpeg::media::Type::Video).unwrap());
    decoders.video = Some(VideoDecoder::new(&picture, None, false).unwrap());
    shared.set_info(MediaInfo::default());
    shared.reset_queues(shared.serial());
    shared.slow_converting(std::time::Duration::from_millis(200));
    let demuxer = Demuxer {
        packets: Mutex::new(Packets::new(shared.serial())),
        wake: Condvar::new(),
        limits: FILE_READ_AHEAD,
        shared: shared.clone(),
        publishes: false,
    };
    (decoders, demuxer)
}

fn scrub_session(shared: &Arc<Shared>) -> Session<'_> {
    Session {
        shared,
        name: "clip.mp4",
        serial: shared.serial(),
        seek_target: Some(19.0),
        settled: true,
        scrub: true,
        start_offset: None,
        captions_wait: false,
        leads: true,
        converts_apart: true,
    }
}

#[test]
fn a_scrub_waiting_for_the_one_under_way_takes_the_frame_its_making() {
    let shared = Arc::new(Shared::new(None, 1.0));
    let (decoders, demuxer) = scrubbing_apart(&shared);
    let mut decoders = decoders;
    let mut session = scrub_session(&shared);
    decoders.video.as_mut().unwrap().make_apart(18.0, &session);
    let serial = shared.new_serial();
    assert!(waits(&mut session, &decoders, &demuxer, serial));
    let queued: Vec<(f64, u64)> = (shared.frames().unwrap().iter())
        .map(|frame| (frame.pts, frame.serial))
        .collect();
    assert_eq!(queued, [(18.0, serial)]);
}

#[test]
fn a_scrub_after_one_that_reached_its_frame_carries_the_frame_made_apart_over() {
    let shared = Arc::new(Shared::new(None, 1.0));
    let (decoders, demuxer) = scrubbing_apart(&shared);
    let mut decoders = decoders;
    let mut session = scrub_session(&shared);
    // Not landed: it seeks.
    session.settled = false;
    decoders.video.as_mut().unwrap().make_apart(19.0, &session);
    let serial = shared.new_serial();
    seek_to(
        &mut session,
        &mut decoders,
        &demuxer,
        3.0,
        serial,
        SeekMode::Scrub,
    );
    let queued: Vec<(f64, u64)> = (shared.frames().unwrap().iter())
        .map(|frame| (frame.pts, frame.serial))
        .collect();
    assert_eq!(queued, [(19.0, serial)], "shown till 3 s's");
}

#[test]
fn the_frame_made_apart_takes_room_in_the_queue() {
    let (mut decoders, demuxer, shared) = playing(&Source::File(fixture("clip.mp4")));
    let most = decoders.video.as_ref().unwrap().max_queued_frames();
    shared.queue((3..most).map(|frame| frame_at(frame as f64 * 0.04)));
    assert_eq!(shared.queued_frames(), most - 1);
    shared.slow_converting(std::time::Duration::from_millis(200));
    let mut session = Session {
        converts_apart: true,
        ..landed(&shared, &demuxer)
    };
    decoders.video.as_mut().unwrap().make_apart(0.0, &session);
    assert!(
        !decode_video(&mut session, &mut decoders, &demuxer),
        "no room"
    );
    decoders.video.as_ref().unwrap().converted();
    assert_eq!(shared.queued_frames(), most);
}

#[test]
fn with_no_packet_for_now_its_picture_ends_once_the_frame_made_apart_is_queued() {
    let (mut decoders, demuxer, shared) = playing(&Source::File(fixture("clip.mp4")));
    let mut session = Session {
        converts_apart: true,
        ..landed(&shared, &demuxer)
    };
    // Read as far ahead as it may, the next of the picture further on.
    {
        let mut packets = demuxer.packets.lock();
        packets.video = decoders.video_queue(decoders.video.as_ref().unwrap());
        packets.bytes = usize::MAX / 2;
    }
    shared.slow_converting(std::time::Duration::from_millis(200));
    decoders.video.as_mut().unwrap().make_apart(0.08, &session);
    assert!(!decode_video(&mut session, &mut decoders, &demuxer));
    assert!(shared.video_ended());
    assert_eq!(shared.queued_frames(), 3, "the frame made apart too");
}

#[test]
fn a_players_frames_decoded_on_the_gpu_are_made_into_pictures_apart_on_macos() {
    let clip = fixture("clip.mp4");
    let input = ffmpeg_safe::input_file(&clip).unwrap();
    let stream = StreamInfo::of(&input.streams().best(ffmpeg::media::Type::Video).unwrap());
    let on_gpu = VideoDecoder::new(&stream, None, true)
        .unwrap()
        .on_hardware();
    let options = PlayerOptions {
        hardware_decoding: true,
        ..options(false, false)
    };
    let mut player = Player::open(Source::File(clip), None, options);
    let shown = wait_until(std::time::Duration::from_secs(5), || {
        player.tick();
        player.frame_pts().is_some()
    });
    assert!(shown);
    let made = player.made_apart();
    let apart = on_gpu && cfg!(target_os = "macos");
    assert_eq!(made > 0, apart, "{made} made apart, on the GPU: {on_gpu}");
}

/// A decode thread's decoders of `clip-ip.mkv`, its video decoded on the
/// GPU where it can be, and its demuxer, every packet read; and whether
/// it's decoded on the GPU.
fn read_through(shared: &Arc<Shared>) -> (Decoders, Demuxer, bool) {
    let clip = fixture("clip-ip.mkv");
    let mut input = ffmpeg_safe::input_file(&clip).unwrap();
    let mut decoders = Decoders::new(&input, OPTIONS, &Source::File(clip));
    let video = VideoDecoder::new(&decoders.streams[0], None, true).unwrap();
    let on_gpu = video.on_hardware();
    let queue = decoders.video_queue(&video);
    decoders.video = Some(video);
    let demuxer = Demuxer {
        packets: Mutex::new(Packets {
            video: queue,
            ..Packets::new(shared.serial())
        }),
        wake: Condvar::new(),
        limits: FILE_READ_AHEAD,
        shared: shared.clone(),
        publishes: false,
    };
    for (_, packet) in input.packets() {
        demuxer.packets.lock().read(packet);
    }
    demuxer.packets.lock().eof = true;
    (decoders, demuxer, on_gpu)
}

/// How many of its packets `demuxer` holds yet.
fn left(demuxer: &Demuxer) -> usize {
    demuxer
        .packets
        .lock()
        .video
        .as_ref()
        .map_or(0, |queue| queue.len())
}

#[test]
fn played_faster_than_real_time_its_decode_thread_queues_each_decoders_runs_in_turn() {
    let shared = Arc::new(Shared::new(None, 1.0));
    // Each decoder at 10 ms a frame.
    shared.slow_decoding(std::time::Duration::from_millis(10));
    let (mut decoders, demuxer, on_gpu) = read_through(&shared);
    let mut session = landed(&shared, &demuxer);
    shared.reset_queues(shared.serial());
    shared.clock().set(-10.0);
    shared.clock().set_rate(4.0);
    shared.clock().start();
    let mut queued = Vec::new();
    let mut left_at_first = None;
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !decoders.video.as_ref().unwrap().finished {
        assert!(std::time::Instant::now() < until, "queued {queued:?}");
        if !decode_video(&mut session, &mut decoders, &demuxer) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let frames: Vec<_> = shared.frames().unwrap().drain(..).collect();
        if !frames.is_empty() {
            left_at_first.get_or_insert(left(&demuxer));
        }
        queued.extend(frames.iter().map(|frame| (frame.pts * 25.0).round() as i64));
    }
    assert_eq!(queued, (0..50).collect::<Vec<_>>());
    let twinned = shared.decoded_twinned();
    let two = on_gpu && cfg!(target_os = "macos");
    assert_eq!(twinned, if two { 25 } else { 0 }, "on the GPU: {on_gpu}");
    // As they come, not once its packets have ended.
    assert!(left_at_first > Some(0), "{left_at_first:?} left");
}

#[test]
fn its_frames_queued_full_its_decode_thread_still_gives_out_the_runs_after_them() {
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.slow_decoding(std::time::Duration::from_millis(10));
    let (mut decoders, demuxer, on_gpu) = read_through(&shared);
    if !(on_gpu && cfg!(target_os = "macos")) {
        return;
    }
    let most = decoders.video.as_ref().unwrap().max_queued_frames();
    let mut session = landed(&shared, &demuxer);
    shared.reset_queues(shared.serial());
    shared.clock().set(-10.0);
    shared.clock().set_rate(4.0);
    shared.clock().start();
    // None taken off the queue: the second decoder's run and its own
    // after it are decoded all the same, the queue no fuller.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while left(&demuxer) > 0 {
        assert!(std::time::Instant::now() < until, "{} left", left(&demuxer));
        if !decode_video(&mut session, &mut decoders, &demuxer) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let queued = shared.frames().unwrap().len();
        assert!(queued <= most, "{queued} queued");
    }
    let mut queued = Vec::new();
    while !decoders.video.as_ref().unwrap().finished {
        assert!(std::time::Instant::now() < until, "queued {queued:?}");
        if !decode_video(&mut session, &mut decoders, &demuxer) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let frames: Vec<_> = shared.frames().unwrap().drain(..).collect();
        queued.extend(frames.iter().map(|frame| (frame.pts * 25.0).round() as i64));
    }
    assert_eq!(queued, (0..50).collect::<Vec<_>>());
}

#[test]
fn with_frames_of_its_runs_still_to_come_its_decode_thread_doesnt_say_its_video_ended() {
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.new_serial();
    shared.slow_decoding(std::time::Duration::from_millis(10));
    let (mut decoders, demuxer, on_gpu) = read_through(&shared);
    if !(on_gpu && cfg!(target_os = "macos")) {
        return;
    }
    // Every packet read, and more to come.
    demuxer.packets.lock().eof = false;
    let mut session = landed(&shared, &demuxer);
    shared.reset_queues(shared.serial());
    shared.clock().set(-10.0);
    shared.clock().set_rate(4.0);
    shared.clock().start();
    // None taken off the queue, so the rest are held, or out of the
    // second decoder, when it has no packet for now.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while left(&demuxer) > 0 {
        assert!(std::time::Instant::now() < until, "{} left", left(&demuxer));
        if !decode_video(&mut session, &mut decoders, &demuxer) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
    // Read as far ahead as it may, the next of the picture further on.
    demuxer.packets.lock().bytes = usize::MAX / 2;
    for _ in 0..20 {
        decode_video(&mut session, &mut decoders, &demuxer);
        assert!(!shared.video_ended());
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    // Taken off as they come, it ends once all are queued.
    let mut queued = Vec::new();
    while queued.len() < 50 || !shared.video_ended() {
        assert!(std::time::Instant::now() < until, "queued {queued:?}");
        if !decode_video(&mut session, &mut decoders, &demuxer) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let frames: Vec<_> = shared.frames().unwrap().drain(..).collect();
        queued.extend(frames.iter().map(|frame| (frame.pts * 25.0).round() as i64));
    }
    assert_eq!(queued, (0..50).collect::<Vec<_>>());
}
