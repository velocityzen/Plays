use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ffmpeg::Rational;
use ffmpeg_next as ffmpeg;
use parking_lot::{Condvar, Mutex};

use super::captions::tests::captioned;
use super::decoders::Decoders;
use super::decoders::tests::{frame_at, playing, playing_as, playing_on};
use super::demux::{Demuxer, FILE_READ_AHEAD, Packets};
use super::rest::Rest;
use super::video::VideoDecoder;
use super::{
    DecodeOptions, Seek, SeekMode, Session, Shared, StreamInfo, decode_video, seek_to, waits,
    wake_as,
};
use crate::certificates::Certificates;
use crate::clock::Time;
use crate::filtering::SharedFilters;
use crate::frame_cache::tests::picture;
use crate::frame_cache::{self, Decoded, FrameCache, Keeper, Made};
use crate::picture::SharedTone;
use crate::player::{Player, PlayerOptions};
use crate::source::Source;
use crate::testing::{changed, changes, fixture, until, wait_for_change};
use crate::tests::{options, stepped_options};

/// To decode with, scaled down to `max_short_side`, on the GPU if `hardware`:
/// from this thread's pool, and nothing recorded.
pub(in crate::decoder) fn decoding(max_short_side: Option<u32>, hardware: bool) -> DecodeOptions {
    DecodeOptions {
        max_short_side,
        hardware,
        live_recording: 0,
        decoders: crate::testing::resources().decoders,
        certificates: Certificates::default(),
        tone: SharedTone::default(),
        filters: SharedFilters::default(),
        fonts: None,
    }
}

/// A player's shared state on a time the test steps, and the time.
pub(in crate::decoder) fn stepped_shared() -> (Arc<Shared>, Time) {
    let time = Time::stepped(Instant::now());
    (Arc::new(Shared::on(None, 1.0, time.clone())), time)
}

/// A path with a zero in it, which no file has, nor can a thread's name:
/// the player says it can't be opened, and plays nothing in its place.
#[test]
fn a_path_with_a_zero_in_it_is_said_not_to_open() {
    let mut path = fixture("clip.mp4").into_os_string();
    path.push("\0.mp4");
    let source = Source::File(path.into());
    let mut player = Player::open(source.clone(), None, stepped_options(true, false).0);
    until(|| {
        player.tick();
        player.error().is_some() || player.frame_pts().is_some()
    });
    let why = player.error().expect("it doesn't open").to_string();
    assert!(why.contains(&format!("could not open {source}")), "{why}");
    assert_eq!(player.frame_pts(), None);
}

/// Run `work`, stepping `time`, which `shared` reads, on by `each`
/// whenever each of its threads at work (`at_work` says how many) waits
/// out a delay a test slowed it by (`Shared::taking`): with how many steps
/// that took. Real work between the delays takes none of the time, so the
/// count shows how the threads' delays overlap, however busy the machine.
/// Once `work` is done, or fails, nothing's slowed any more, and a thread
/// still waiting out a delay goes on.
pub(in crate::decoder) fn stepping<T>(
    shared: &Shared,
    time: &Time,
    each: Duration,
    at_work: impl Fn() -> usize + Sync,
    work: impl FnOnce() -> T,
) -> (T, usize) {
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let stepper = scope.spawn(|| {
            let mut steps = 0;
            loop {
                let mut step = false;
                until(|| {
                    if done.load(Ordering::SeqCst) {
                        return true;
                    }
                    step = shared.taking() && shared.takers() == at_work();
                    step
                });
                if !step {
                    return steps;
                }
                time.step(each);
                steps += 1;
            }
        });
        let ending = Ending {
            shared,
            time,
            done: &done,
        };
        let worked = work();
        drop(ending);
        (worked, stepper.join().unwrap())
    })
}

/// Ends `stepping`, however its work ends.
struct Ending<'a> {
    shared: &'a Shared,
    time: &'a Time,
    done: &'a AtomicBool,
}

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        self.done.store(true, Ordering::SeqCst);
        changed();
        self.shared.slow_decoding(Duration::ZERO);
        self.shared.slow_converting(Duration::ZERO);
        self.shared.slow_picking(Duration::ZERO);
        if self.shared.takers() > 0 {
            self.time.step(Duration::from_secs(3600));
        }
    }
}

/// How many threads are at work, of one that gives frames to be made
/// into pictures apart and the one that makes them, as `making` says
/// (`converting::hooks::Watch::making`): the one but while it waits for a
/// picture, the other while it has a frame.
pub(in crate::decoder) fn giving_apart(
    making: impl Fn() -> (bool, bool) + Sync,
) -> impl Fn() -> usize + Sync {
    move || {
        let (busy, waited_on) = making();
        usize::from(busy) + usize::from(!waited_on)
    }
}

#[test]
fn stepping_steps_once_each_thread_at_work_waits_out_its_delay() {
    let (shared, time) = stepped_shared();
    let each = Duration::from_millis(10);
    // Two threads, three delays each, at once: three steps, not six.
    let (_, steps) = stepping(
        &shared,
        &time,
        each,
        || 2,
        || {
            std::thread::scope(|scope| {
                for _ in 0..2 {
                    scope.spawn(|| (0..3).for_each(|_| shared.take(each)));
                }
            });
        },
    );
    assert_eq!(steps, 3);
    // One after the other: six.
    let (_, steps) = stepping(
        &shared,
        &time,
        each,
        || 1,
        || (0..6).for_each(|_| shared.take(each)),
    );
    assert_eq!(steps, 6);
}

#[test]
fn stepping_waits_while_a_thread_at_work_takes_no_delay_and_lets_go_once_done() {
    let (shared, time) = stepped_shared();
    let each = Duration::from_millis(10);
    let other = AtomicBool::new(false);
    // Said to be two at work, with one taking a delay: no step, till the
    // other's no longer at work.
    let (_, steps) = stepping(
        &shared,
        &time,
        each,
        || 1 + usize::from(!other.load(Ordering::SeqCst)),
        || {
            std::thread::scope(|scope| {
                let taking = scope.spawn(|| shared.take(each));
                until(|| shared.taking());
                assert!(!taking.is_finished(), "stepped with one at work");
                other.store(true, Ordering::SeqCst);
                changed();
                taking.join().unwrap();
            });
        },
    );
    assert_eq!(steps, 1);
    // A thread still waiting out its delay as the work's done goes on.
    shared.slow_decoding(each);
    let taking = std::thread::spawn({
        let shared = shared.clone();
        move || shared.take(shared.slowed())
    });
    let (_, steps) = stepping(&shared, &time, each, || 2, || until(|| shared.taking()));
    assert_eq!(steps, 0);
    taking.join().unwrap();
    assert_eq!(shared.slowed(), Duration::ZERO, "slowed no more");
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

/// A scrub while the one before is decoding its way to its frame waits
/// for that frame, taking its number for it and for what's read, what it
/// decodes from then on that one's way: so a drag faster than frames
/// decode shows some, where they're nearer. Far ahead, behind, and a little
/// ahead, where decoding on would move where that one goes; not once that
/// frame is there, the end reached, for a seek's decoding, before the
/// scrub's landed, while the demuxer seeks, or with no picture. Once it
/// seeks, its own frames aren't on its way.
#[test]
fn a_scrub_waits_for_the_one_decoding_to_its_frame() {
    let clip = fixture("clip.mp4");
    let input = ffmpeg_safe::input_file(&clip).unwrap();
    let mut decoders = Decoders::new(
        &input,
        decoding(None, false),
        &Source::File(clip),
        frame_cache::Place::of_its_own(),
    );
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
        seek_frame: None,
        settled: true,
        scrub: true,
        live: false,
        start_offset: None,
        captions_wait: false,
        leads: false,
        converts_apart: false,
    };

    for time in [25.0, 3.0, 19.5] {
        let serial = shared.new_serial();
        assert!(shared.frames().is_none(), "queued for the scrub before");
        assert!(
            waits(&mut session, &mut decoders, &demuxer, serial),
            "{time}"
        );
        assert!(decoders.video.as_ref().unwrap().waited_for, "{time}");
        assert_eq!(session.serial, serial);
        assert_eq!(demuxer.packets.lock().serial, serial);
        assert!(
            shared.frames().is_some(),
            "{time}: its frame is the new one's"
        );
    }

    let serial = shared.new_serial();
    let none_waits = |session: &mut Session, decoders: &mut Decoders, why: &str| {
        assert!(!waits(session, decoders, &demuxer, serial), "{why}");
        assert_ne!(session.serial, serial, "{why}");
        assert_ne!(demuxer.packets.lock().serial, serial, "{why}");
    };
    let video = decoders.video.as_mut().unwrap();
    video.reached = true;
    none_waits(&mut session, &mut decoders, "its frame there");
    let video = decoders.video.as_mut().unwrap();
    video.reached = false;
    video.finished = true;
    none_waits(&mut session, &mut decoders, "the end reached");
    decoders.video.as_mut().unwrap().finished = false;
    session.scrub = false;
    none_waits(&mut session, &mut decoders, "a seek's decoding");
    session.scrub = true;
    session.settled = false;
    none_waits(&mut session, &mut decoders, "not landed");
    session.settled = true;
    demuxer.packets.lock().seek = Some(Seek {
        target: 0,
        serial: session.serial,
        mode: SeekMode::Scrub,
    });
    none_waits(&mut session, &mut decoders, "the demuxer seeking");
    demuxer.packets.lock().seek = None;
    decoders.video = None;
    none_waits(&mut session, &mut decoders, "no picture");
    decoders.video = Some(VideoDecoder::new(&picture, None, false).unwrap());
    assert!(
        waits(&mut session, &mut decoders, &demuxer, serial),
        "and again"
    );
    // The one it waited for reached its frame.
    decoders.video.as_mut().unwrap().reached = true;
    seek_to(
        &mut session,
        &mut decoders,
        &demuxer,
        19.5,
        serial,
        SeekMode::Scrub,
    );
    assert!(!decoders.video.as_ref().unwrap().waited_for);
}

/// The session of a player `playing` set up, landed, its media known,
/// its packets read for the seek it's at.
pub(super) fn landed<'a>(shared: &'a Arc<Shared>, demuxer: &Demuxer) -> Session<'a> {
    demuxer.packets.lock().serial = shared.serial();
    Session {
        shared,
        name: "clip.mp4",
        serial: shared.serial(),
        seek_target: None,
        seek_frame: None,
        settled: true,
        scrub: false,
        live: false,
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

/// How long making each of a scrub's pictures apart takes, of the time
/// its test steps.
const MAKING: Duration = Duration::from_millis(200);

/// A scrub's decoders, as `a_scrub_waits_for_the_one_decoding_to_its_frame`
/// sets them up, the frames of the scrub under way made into pictures
/// apart, each taking `MAKING`.
fn scrubbing_apart(shared: &Arc<Shared>) -> (Decoders, Demuxer) {
    let clip = fixture("clip.mp4");
    let input = ffmpeg_safe::input_file(&clip).unwrap();
    let mut decoders = Decoders::new(
        &input,
        decoding(None, false),
        &Source::File(clip),
        frame_cache::Place::of_its_own(),
    );
    let picture = StreamInfo::of(&input.streams().best(ffmpeg::media::Type::Video).unwrap());
    decoders.video = Some(VideoDecoder::new(&picture, None, false).unwrap());
    shared.reset_queues(shared.serial());
    shared.slow_converting(MAKING);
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
        seek_frame: None,
        settled: true,
        scrub: true,
        live: false,
        start_offset: None,
        captions_wait: false,
        leads: true,
        converts_apart: true,
    }
}

#[test]
fn a_scrub_waiting_for_the_one_under_way_takes_the_frame_its_making() {
    let (shared, time) = stepped_shared();
    let (mut decoders, demuxer) = scrubbing_apart(&shared);
    let mut session = scrub_session(&shared);
    let video = decoders.video.as_mut().unwrap();
    video.make_apart(18.0, &session);
    let watch = video.converting_watch().unwrap();
    let serial = shared.new_serial();
    let at_work = giving_apart(|| watch.making());
    let (waited, steps) = stepping(&shared, &time, MAKING, at_work, || {
        waits(&mut session, &mut decoders, &demuxer, serial)
    });
    assert!(waited);
    assert_eq!(steps, 1, "made while it waited");
    let queued: Vec<(f64, u64, bool)> = (shared.frames().unwrap().iter())
        .map(|frame| (frame.pts, frame.serial, frame.lead))
        .collect();
    assert_eq!(queued, [(18.0, serial, true)], "on its way");
}

#[test]
fn a_scrub_after_one_that_reached_its_frame_carries_the_frame_made_apart_over() {
    let (shared, time) = stepped_shared();
    let (mut decoders, demuxer) = scrubbing_apart(&shared);
    let mut session = scrub_session(&shared);
    // Not landed: it seeks.
    session.settled = false;
    let video = decoders.video.as_mut().unwrap();
    video.make_apart(19.0, &session);
    let watch = video.converting_watch().unwrap();
    let serial = shared.new_serial();
    let at_work = giving_apart(|| watch.making());
    let (_, steps) = stepping(&shared, &time, MAKING, at_work, || {
        seek_to(
            &mut session,
            &mut decoders,
            &demuxer,
            3.0,
            serial,
            SeekMode::Scrub,
        );
    });
    assert_eq!(steps, 1, "made while it sought");
    let queued: Vec<(f64, u64, bool)> = (shared.frames().unwrap().iter())
        .map(|frame| (frame.pts, frame.serial, frame.lead))
        .collect();
    assert_eq!(queued, [(19.0, serial, true)], "on 3 s's way");
}

#[test]
fn the_frame_made_apart_takes_room_in_the_queue() {
    let time = Time::stepped(Instant::now());
    let (mut decoders, demuxer, shared) = playing_on(&Source::File(fixture("clip.mp4")), &time);
    let most = decoders.video.as_ref().unwrap().max_queued_frames();
    shared.queue((3..most).map(|frame| frame_at(frame as f64 * 0.04)));
    assert_eq!(shared.queued_frames(), most - 1);
    shared.slow_converting(MAKING);
    let mut session = Session {
        converts_apart: true,
        ..landed(&shared, &demuxer)
    };
    let video = decoders.video.as_mut().unwrap();
    video.make_apart(0.0, &session);
    let watch = video.converting_watch().unwrap();
    let at_work = giving_apart(|| watch.making());
    let (decoded, steps) = stepping(&shared, &time, MAKING, at_work, || {
        let decoded = decode_video(&mut session, &mut decoders, &demuxer);
        decoders.video.as_ref().unwrap().converted();
        decoded
    });
    assert!(!decoded, "no room");
    assert_eq!(steps, 1);
    assert_eq!(shared.queued_frames(), most);
}

#[test]
fn with_no_packet_for_now_its_picture_ends_once_the_frame_made_apart_is_queued() {
    let time = Time::stepped(Instant::now());
    let (mut decoders, demuxer, shared) = playing_on(&Source::File(fixture("clip.mp4")), &time);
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
    shared.slow_converting(MAKING);
    let video = decoders.video.as_mut().unwrap();
    video.make_apart(0.08, &session);
    let watch = video.converting_watch().unwrap();
    let at_work = giving_apart(|| watch.making());
    let (decoded, steps) = stepping(&shared, &time, MAKING, at_work, || {
        decode_video(&mut session, &mut decoders, &demuxer)
    });
    assert!(!decoded);
    assert_eq!(steps, 1, "it waited for it");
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
    until(|| {
        player.tick();
        player.frame_pts().is_some()
    });
    if test_skipped::gpu_refused(player.refused()) {
        return;
    }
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
    let mut decoders = Decoders::new(
        &input,
        decoding(None, false),
        &Source::File(clip),
        frame_cache::Place::of_its_own(),
    );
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
    demuxer.packets.lock().at_end();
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

/// How long each decoder takes over a frame, of the time the tests of
/// playing faster than real time step.
const DECODING: Duration = Duration::from_millis(10);

/// A decode thread's shared state, on a time the test steps, each of its
/// decoders taking `DECODING` a frame, its clock running at 4× from 10 s
/// before its start; with the time, its decoders and its demuxer
/// (`read_through`), and whether it decodes on the GPU.
fn played_fast(serial: bool) -> (Arc<Shared>, Time, Decoders, Demuxer, bool) {
    let (shared, time) = stepped_shared();
    if serial {
        shared.new_serial();
    }
    shared.slow_decoding(DECODING);
    let (decoders, demuxer, on_gpu) = read_through(&shared);
    (shared, time, decoders, demuxer, on_gpu)
}

/// Run the clock of `shared` at 4× from 10 s before its start, its queue
/// started for its seek.
fn run_fast(shared: &Shared) {
    shared.reset_queues(shared.serial());
    shared.clock().set(-10.0);
    shared.clock().set_rate(4.0);
    shared.clock().start();
}

/// A round of the decode thread's, and the frames it queued, taken off
/// the queue: waiting, where it had nothing to do and queued none, for
/// another thread to change something, as the decode thread waits to be
/// woken.
fn round(session: &mut Session, decoders: &mut Decoders, demuxer: &Demuxer) -> Vec<i64> {
    let seen = changes();
    let decoded = decode_video(session, decoders, demuxer);
    let frames: Vec<_> = session.shared.frames().unwrap().drain(..).collect();
    if !decoded && frames.is_empty() {
        wait_for_change(seen);
    }
    frames
        .iter()
        .map(|frame| (frame.pts * 25.0).round() as i64)
        .collect()
}

#[test]
fn played_faster_than_real_time_its_decode_thread_queues_each_decoders_runs_in_turn() {
    let (shared, time, mut decoders, demuxer, on_gpu) = played_fast(false);
    let mut session = landed(&shared, &demuxer);
    run_fast(&shared);
    let each_taking = || shared.takers();
    let ((queued, left_at_first), _) = stepping(&shared, &time, DECODING, each_taking, || {
        let mut queued = Vec::new();
        let mut left_at_first = None;
        while !decoders.video.as_ref().unwrap().finished {
            let frames = round(&mut session, &mut decoders, &demuxer);
            if !frames.is_empty() {
                left_at_first.get_or_insert(left(&demuxer));
            }
            queued.extend(frames);
        }
        (queued, left_at_first)
    });
    if test_skipped::gpu_refused(shared.refused()) {
        return;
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
    let (shared, time, mut decoders, demuxer, on_gpu) = played_fast(false);
    if !(on_gpu && cfg!(target_os = "macos")) {
        return;
    }
    let most = decoders.video.as_ref().unwrap().max_queued_frames();
    let mut session = landed(&shared, &demuxer);
    run_fast(&shared);
    let each_taking = || shared.takers();
    let (queued, _) = stepping(&shared, &time, DECODING, each_taking, || {
        // None taken off the queue: the second decoder's run and its own
        // after it are decoded all the same, the queue no fuller. Not
        // where the GPU refuses either: its own then decodes them all, and
        // waits for room in the queue.
        while left(&demuxer) > 0 && !shared.refused() {
            let seen = changes();
            if !decode_video(&mut session, &mut decoders, &demuxer) {
                wait_for_change(seen);
            }
            let queued = shared.frames().unwrap().len();
            assert!(queued <= most, "{queued} queued");
        }
        let mut queued = Vec::new();
        while !decoders.video.as_ref().unwrap().finished {
            queued.extend(round(&mut session, &mut decoders, &demuxer));
        }
        queued
    });
    if test_skipped::gpu_refused(shared.refused()) {
        return;
    }
    assert_eq!(queued, (0..50).collect::<Vec<_>>());
}

#[test]
fn with_frames_of_its_runs_still_to_come_its_decode_thread_doesnt_say_its_video_ended() {
    let (shared, time, mut decoders, demuxer, on_gpu) = played_fast(true);
    if !(on_gpu && cfg!(target_os = "macos")) {
        return;
    }
    // Every packet read, and more to come.
    demuxer.packets.lock().read_on();
    let mut session = landed(&shared, &demuxer);
    run_fast(&shared);
    let each_taking = || shared.takers();
    let (queued, _) = stepping(&shared, &time, DECODING, each_taking, || {
        // None taken off the queue, so the rest are held, or out of the
        // second decoder, when it has no packet for now. Not where the
        // GPU refuses either, as its own then waits for room.
        while left(&demuxer) > 0 && !shared.refused() {
            let seen = changes();
            if !decode_video(&mut session, &mut decoders, &demuxer) {
                wait_for_change(seen);
            }
        }
        if shared.refused() {
            return Vec::new();
        }
        // Read as far ahead as it may, the next of the picture further
        // on: once neither decoder has anything it can do, it's still
        // not said to have ended.
        demuxer.packets.lock().bytes = usize::MAX / 2;
        let twin = decoders.video.as_ref().unwrap().twin_watch().unwrap();
        until(|| {
            let decoded = decode_video(&mut session, &mut decoders, &demuxer);
            assert!(!shared.video_ended());
            !decoded && !twin.is_working()
        });
        assert!(!shared.video_ended());
        // Taken off as they come, it ends once all are queued.
        let mut queued = Vec::new();
        while queued.len() < 50 || !shared.video_ended() {
            queued.extend(round(&mut session, &mut decoders, &demuxer));
        }
        queued
    });
    if test_skipped::gpu_refused(shared.refused()) {
        return;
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
    /// The time player 2 reads, which stands still till it's stepped.
    time: Time,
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
/// playing at 1×, its clock at the start on a time that stands still, its
/// first two frames queued (`playing`), player 1 having kept `ahead`
/// frames after those.
fn beside(ahead: usize) -> (Decoders, Demuxer, Arc<Shared>, Beside) {
    let file = Some("clip.mp4".to_owned());
    let joined = [
        frame_cache::hooks::join(file.clone()),
        frame_cache::hooks::join(file),
    ];
    let cache = joined[0].cache.clone();
    let time = Time::stepped(Instant::now());
    let place = frame_cache::Place {
        cache: cache.clone(),
        taker: 2,
    };
    let shared = Arc::new(Shared::on(None, 1.0, time.clone()));
    let clip = Source::File(fixture("clip.mp4"));
    let (decoders, demuxer, shared) = playing_as(&clip, shared, place);
    let video = decoders.video.as_ref().unwrap();
    let (made, duration) = (video.made(), video.frame_duration);
    for taker in [1, 2] {
        cache.open_for(taker, made);
        cache.play_for(taker, Some(1.0), 0.0);
    }
    shared.clock().start();
    let mut beside = Beside {
        _joined: joined,
        cache,
        made,
        duration,
        last: shared.queued_until().unwrap(),
        time,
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
fn following_it_goes_on_so_as_its_asked_to_wake_but_not_as_it_seeks() {
    let (mut decoders, demuxer, shared, _beside) = beside(2);
    let mut session = landed(&shared, &demuxer);
    while decode_video(&mut session, &mut decoders, &demuxer) {}
    let rest = Rest::default();
    let mut following_after = |asked| {
        wake_as(asked, &rest, &session, &mut decoders, &demuxer).unwrap();
        (decoders.following().is_some(), decoders.video.is_some())
    };
    let (follows, decodes) = ((true, false), (false, true));
    assert_eq!(following_after((false, true)), follows, "as it plays on");
    assert_eq!(following_after((true, true)), decodes, "as it seeks");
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
    shared.slow_converting(MAKING);
    let video = decoders.video.as_mut().unwrap();
    video.make_apart(kept[0], &session);
    let watch = video.converting_watch().unwrap();
    let at_work = giving_apart(|| watch.making());
    let (decoded, steps) = stepping(&shared, &beside.time, MAKING, at_work, || {
        decode_video(&mut session, &mut decoders, &demuxer)
    });
    assert!(decoded);
    assert_eq!(steps, 1, "it waited for it");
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
    let frame_cache::Place { cache, taker } = decoders.place.clone();
    let other = taker + 1;
    for taker in [taker, other] {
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
        taker: other,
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
