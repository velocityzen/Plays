use std::sync::Arc;

use ffmpeg::Rational;
use ffmpeg_next as ffmpeg;
use parking_lot::{Condvar, Mutex};

use super::captions::tests::captioned;
use super::decoders::Decoders;
use super::decoders::tests::{frame_at, playing, playing_as};
use super::demux::{Demuxer, FILE_READ_AHEAD, Packets};
use super::video::VideoDecoder;
use super::{
    DecodeOptions, MediaInfo, Rest, Seek, SeekMode, Session, Shared, StreamInfo, decode_video,
    seek_to, waits,
};
use crate::media::frame_cache::tests::picture;
use crate::media::frame_cache::{self, Decoded, FrameCache, Keeper, Made};
use crate::media::player::{Player, PlayerOptions};
use crate::media::source::Source;
use crate::media::tests::{options, until_shown};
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
/// apart, each made once it's waited for.
fn scrubbing_apart(shared: &Arc<Shared>) -> (Decoders, Demuxer) {
    let clip = fixture("clip.mp4");
    let input = ffmpeg_safe::input_file(&clip).unwrap();
    let mut decoders = Decoders::new(&input, OPTIONS, &Source::File(clip));
    let picture = StreamInfo::of(&input.streams().best(ffmpeg::media::Type::Video).unwrap());
    decoders.video = Some(VideoDecoder::new(&picture, None, false).unwrap());
    shared.set_info(MediaInfo::default());
    shared.reset_queues(shared.serial());
    shared.convert_once_waited_for();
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
    shared.convert_once_waited_for();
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
    shared.convert_once_waited_for();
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
    until_shown(&mut player);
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

/// Its clock running at 4×, standing still 10 s before the start: however
/// long decoding takes, no frame is late.
fn running_fast(shared: &Shared) {
    let clock = shared.clock();
    clock.stand_still();
    clock.set(-10.0);
    clock.set_rate(4.0);
    clock.start();
}

/// A round of the decode thread's, then `take` whatever's queued: where
/// nothing comes of either, it waits till something does, as a second
/// decoder's frames.
fn round(
    session: &mut Session,
    decoders: &mut Decoders,
    demuxer: &Demuxer,
    take: impl FnOnce() -> bool,
) {
    let news = session.shared.news();
    let seen = news.seen();
    let decoded = decode_video(session, decoders, demuxer);
    if !(take() | decoded) {
        news.wait_past(seen);
    }
}

/// The frames queued, by number, taken off the queue into `queued`:
/// whether any were.
fn take_into(shared: &Shared, queued: &mut Vec<i64>) -> bool {
    let frames: Vec<_> = shared.frames().unwrap().drain(..).collect();
    queued.extend(frames.iter().map(|frame| (frame.pts * 25.0).round() as i64));
    !frames.is_empty()
}

#[test]
fn played_faster_than_real_time_its_decode_thread_queues_each_decoders_runs_in_turn() {
    let shared = Arc::new(Shared::new(None, 1.0));
    let (mut decoders, demuxer, on_gpu) = read_through(&shared);
    let mut session = landed(&shared, &demuxer);
    shared.reset_queues(shared.serial());
    running_fast(&shared);
    let mut queued = Vec::new();
    let mut left_at_first = None;
    while !decoders.video.as_ref().unwrap().finished {
        round(&mut session, &mut decoders, &demuxer, || {
            let took = take_into(&shared, &mut queued);
            if took {
                left_at_first.get_or_insert(left(&demuxer));
            }
            took
        });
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
    let (mut decoders, demuxer, on_gpu) = read_through(&shared);
    if !(on_gpu && cfg!(target_os = "macos")) {
        return;
    }
    let most = decoders.video.as_ref().unwrap().max_queued_frames();
    let mut session = landed(&shared, &demuxer);
    shared.reset_queues(shared.serial());
    running_fast(&shared);
    // None taken off the queue: the second decoder's run and its own
    // after it are decoded all the same, the queue no fuller.
    while left(&demuxer) > 0 {
        round(&mut session, &mut decoders, &demuxer, || false);
        let queued = shared.frames().unwrap().len();
        assert!(queued <= most, "{queued} queued");
    }
    let mut queued = Vec::new();
    while !decoders.video.as_ref().unwrap().finished {
        round(&mut session, &mut decoders, &demuxer, || {
            take_into(&shared, &mut queued)
        });
    }
    assert_eq!(queued, (0..50).collect::<Vec<_>>());
}

#[test]
fn with_frames_of_its_runs_still_to_come_its_decode_thread_doesnt_say_its_video_ended() {
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.new_serial();
    let (mut decoders, demuxer, on_gpu) = read_through(&shared);
    if !(on_gpu && cfg!(target_os = "macos")) {
        return;
    }
    // Every packet read, and more to come.
    demuxer.packets.lock().eof = false;
    let mut session = landed(&shared, &demuxer);
    shared.reset_queues(shared.serial());
    running_fast(&shared);
    // None taken off the queue, so the rest are held, or out of the
    // second decoder, when it has no packet for now.
    while left(&demuxer) > 0 {
        round(&mut session, &mut decoders, &demuxer, || false);
    }
    // Read as far ahead as it may, the next of the picture further on.
    demuxer.packets.lock().bytes = usize::MAX / 2;
    for _ in 0..20 {
        decode_video(&mut session, &mut decoders, &demuxer);
        assert!(!shared.video_ended());
    }
    // Taken off as they come, it ends once all are queued.
    let mut queued = Vec::new();
    while queued.len() < 50 || !shared.video_ended() {
        round(&mut session, &mut decoders, &demuxer, || {
            take_into(&shared, &mut queued)
        });
    }
    assert_eq!(queued, (0..50).collect::<Vec<_>>());
}

/// Player 1 of `clip.mp4`, playing beside player 2, which the tests decode
/// for, its playhead a second in front: the frames it kept.
struct Beside {
    _joined: [frame_cache::Joined; 2],
    cache: Arc<FrameCache>,
    made: Made,
    duration: f64,
    /// The time of the frame it kept last.
    last: f64,
}

impl Beside {
    /// Keep the frame after the one kept last, playing: its time.
    fn keep(&mut self) -> f64 {
        let pts = self.last + self.duration;
        let frame = Decoded {
            pts,
            timestamp: None,
            picture: picture(4),
            duration: self.duration,
            after: Some(self.last),
        };
        let keeper = Keeper {
            taker: 1,
            seek: 1,
            around: 1.0,
            playing: true,
        };
        assert!(self.cache.keep(self.made, frame, keeper));
        self.last = pts;
        pts
    }
}

/// Decoders for `clip.mp4` as player 2 of the file beside player 1, both
/// playing at 1×, its clock standing at the start, its first two frames
/// queued (`playing`), player 1 having kept `ahead` frames after those.
fn beside(ahead: usize) -> (Decoders, Demuxer, Arc<Shared>, Beside) {
    let file = Some("clip.mp4".to_owned());
    let joined = [frame_cache::join(file.clone()), frame_cache::join(file)];
    let cache = joined[0].cache.clone();
    let shared = Arc::new(Shared::caching(None, 1.0, cache.clone(), 2));
    let (decoders, demuxer, shared) = playing_as(&Source::File(fixture("clip.mp4")), shared);
    let video = decoders.video.as_ref().unwrap();
    let (made, duration) = (video.made(), video.frame_duration);
    for taker in [1, 2] {
        cache.open_for(taker, made);
        cache.play_for(taker, Some(1.0), 0.0);
    }
    let clock = shared.clock();
    clock.stand_still();
    clock.start();
    let mut beside = Beside {
        _joined: joined,
        cache,
        made,
        duration,
        last: shared.queued_until().unwrap(),
    };
    for _ in 0..ahead {
        beside.keep();
    }
    (decoders, demuxer, shared, beside)
}

/// The times of the frames queued.
fn queued(shared: &Shared) -> Vec<f64> {
    (shared.frames().unwrap().iter())
        .map(|frame| frame.pts)
        .collect()
}

#[test]
fn playing_beside_one_ahead_it_queues_the_frames_that_one_keeps_and_lets_its_own_decoder_go() {
    let (mut decoders, demuxer, shared, beside) = beside(3);
    let first = queued(&shared);
    let mut session = landed(&shared, &demuxer);
    while decode_video(&mut session, &mut decoders, &demuxer) {}
    assert!(decoders.following().is_some());
    assert!(decoders.video.is_none(), "its decoder let go of");
    assert!(
        demuxer.packets.lock().video.is_none(),
        "no video read for it"
    );
    let queued = queued(&shared);
    assert_eq!(queued.len(), first.len() + 3);
    assert_eq!(queued.last(), Some(&beside.last), "to the last kept");
    assert_eq!(shared.followed(), 3);
}

#[test]
fn a_file_is_known_with_its_start_so_its_previews_are_there_at_once() {
    let fixture = fixture("clip.mp4");
    let player = Player::open(Source::File(fixture), None, options(false, false));
    let shared = player.shared();
    shared.news().until(|| player.is_known());
    assert!(shared.known_from());
    assert!(player.previews().is_some());
}

#[test]
fn following_one_level_with_it_it_waits_for_the_next_rung_as_that_one_keeps_it() {
    let (mut decoders, demuxer, shared, mut beside) = beside(1);
    let mut session = landed(&shared, &demuxer);
    assert!(decode_video(&mut session, &mut decoders, &demuxer));
    shared.rang();
    assert!(
        !decode_video(&mut session, &mut decoders, &demuxer),
        "it waits"
    );
    assert!(decoders.following().is_some());
    let next = beside.keep();
    assert!(shared.rang(), "rung");
    assert!(decode_video(&mut session, &mut decoders, &demuxer));
    assert_eq!(shared.queued_until(), Some(next));
}

#[test]
fn following_one_that_pauses_it_decodes_its_own_again_from_after_the_frames_queued() {
    let (mut decoders, demuxer, shared, beside) = beside(2);
    let mut session = landed(&shared, &demuxer);
    while decode_video(&mut session, &mut decoders, &demuxer) {}
    assert!(decoders.following().is_some());
    beside.cache.play_for(1, None, 0.0);
    assert!(shared.rang(), "rung as it pauses");
    assert!(decode_video(&mut session, &mut decoders, &demuxer));
    assert!(!decoders.rests());
    let video = decoders.video.as_ref().unwrap();
    assert_eq!(
        video.skip_to,
        Some(beside.last),
        "those queued aren't again"
    );
    let target = (beside.last * 1_000_000.0) as i64;
    assert_eq!(demuxer.packets.lock().rewind, Some(target));
    shared.rang();
    beside.cache.play_for(1, Some(1.0), 0.0);
    assert!(!shared.rang(), "rung no more");
}

#[test]
fn with_its_last_frame_out_made_apart_it_follows_on_after_that_one_queued() {
    let (mut decoders, demuxer, shared, mut beside) = beside(0);
    let kept: Vec<f64> = (0..3).map(|_| beside.keep()).collect();
    let mut session = Session {
        converts_apart: true,
        ..landed(&shared, &demuxer)
    };
    shared.convert_once_waited_for();
    decoders
        .video
        .as_mut()
        .unwrap()
        .make_apart(kept[0], &session);
    assert!(decode_video(&mut session, &mut decoders, &demuxer));
    assert!(decoders.following().is_some());
    let queued = queued(&shared);
    assert_eq!(queued[queued.len() - 2..], kept[..2], "{queued:?}");
}

#[test]
fn following_with_no_more_than_a_frame_queued_it_decodes_its_own_rather_than_wait() {
    let (mut decoders, demuxer, shared, beside) = beside(1);
    let mut session = landed(&shared, &demuxer);
    assert!(decode_video(&mut session, &mut decoders, &demuxer));
    assert!(decoders.following().is_some());
    // The frame queued last shows now, the one it follows level with it.
    shared.clock().set(beside.last);
    assert!(decode_video(&mut session, &mut decoders, &demuxer));
    assert!(!decoders.rests());
}

#[test]
fn alone_or_beside_one_paused_it_decodes_its_own() {
    let (mut decoders, demuxer, shared, beside) = beside(3);
    beside.cache.play_for(1, None, 0.0);
    let mut session = landed(&shared, &demuxer);
    assert!(decode_video(&mut session, &mut decoders, &demuxer));
    assert!(
        decoders.video.is_some() && !decoders.rests(),
        "beside one paused"
    );

    // The one other taker of a cache of its own plays ahead.
    let (mut decoders, demuxer, shared) = playing(&Source::File(fixture("clip.mp4")));
    let made = decoders.video.as_ref().unwrap().made();
    let cache = shared.cache();
    for taker in [0, 1] {
        cache.open_for(taker, made);
        cache.play_for(taker, Some(1.0), 0.0);
    }
    let after = shared.queued_until();
    let frame = Decoded {
        pts: 0.08,
        timestamp: None,
        picture: picture(4),
        duration: 0.04,
        after,
    };
    let keeper = Keeper {
        taker: 1,
        seek: 1,
        around: 0.0,
        playing: true,
    };
    assert!(cache.keep(made, frame, keeper));
    shared.clock().start();
    let mut session = landed(&shared, &demuxer);
    assert!(decode_video(&mut session, &mut decoders, &demuxer));
    assert!(decoders.video.is_some() && !decoders.rests(), "alone");
}
