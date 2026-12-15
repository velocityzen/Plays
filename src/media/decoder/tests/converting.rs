use std::time::Duration;

use super::*;
use crate::media::clock::Time;
use crate::media::decoder::MediaInfo;
use crate::media::decoder::tests::{giving_apart, stepped_shared, stepping};

/// A player's shared state, its queue started for its seek.
fn shared() -> Arc<Shared> {
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.set_info(MediaInfo::default());
    shared.reset_queues(shared.serial());
    shared
}

/// As `shared`, on a time the test steps, and the time.
fn stepped() -> (Arc<Shared>, Time) {
    let (shared, time) = stepped_shared();
    shared.set_info(MediaInfo::default());
    shared.reset_queues(shared.serial());
    (shared, time)
}

fn spawned(shared: &Arc<Shared>) -> Converting {
    Converting::spawn(shared.clone(), "test", None).unwrap()
}

fn job(pts: f64, serial: u64) -> Job {
    Job::grey(pts, serial)
}

/// The times of the frames queued for the current seek.
fn queued(shared: &Shared) -> Vec<f64> {
    (shared.frames())
        .map(|frames| frames.iter().map(|frame| frame.pts).collect())
        .unwrap_or_default()
}

fn times(frames: usize) -> Vec<f64> {
    (0..frames).map(|i| i as f64 / 25.0).collect()
}

#[test]
fn frames_given_come_out_in_order_each_once_with_what_they_show_by() {
    let shared = shared();
    let converting = spawned(&shared);
    for &pts in &times(12) {
        // A scrub's keyframe first.
        let job = Job {
            lead: pts == 0.0,
            ..job(pts, shared.serial())
        };
        assert!(converting.convert(job));
    }
    converting.wait();
    let shown: Vec<(f64, Option<i64>, bool)> = (shared.frames().unwrap().iter())
        .map(|frame| (frame.pts, frame.timestamp, frame.lead))
        .collect();
    let expected: Vec<(f64, Option<i64>, bool)> = (times(12).into_iter().enumerate())
        .map(|(i, pts)| (pts, Some(i as i64), i == 0))
        .collect();
    assert_eq!(shown, expected);
}

/// How long making each picture takes, of the time a test steps.
const MAKING: Duration = Duration::from_millis(100);

#[test]
fn the_frame_being_made_counts_as_queued_till_it_is() {
    let (shared, time) = stepped();
    let converting = spawned(&shared);
    shared.slow_converting(MAKING);
    assert_eq!(converting.in_flight(), 0);
    assert!(converting.convert(job(0.0, shared.serial())));
    assert_eq!((converting.in_flight(), queued(&shared).len()), (1, 0));
    let watch = converting.watch();
    let at_work = giving_apart(|| watch.making());
    let (_, steps) = stepping(&shared, &time, MAKING, at_work, || converting.wait());
    assert_eq!(steps, 1);
    assert_eq!((converting.in_flight(), queued(&shared).len()), (0, 1));
}

#[test]
fn a_seek_while_a_frame_is_made_lets_it_go_and_the_next_seeks_come() {
    let (shared, time) = stepped();
    let converting = spawned(&shared);
    shared.slow_converting(MAKING);
    let before = shared.serial();
    assert!(converting.convert(job(0.0, before)));
    crate::testing::until(|| shared.taking());
    let serial = shared.new_serial();
    shared.reset_queues(serial);
    let watch = converting.watch();
    let at_work = giving_apart(|| watch.making());
    let (_, steps) = stepping(&shared, &time, MAKING, at_work, || {
        // Given once that one's let go of.
        assert!(converting.convert(job(5.0, serial)));
        converting.wait();
    });
    assert_eq!(steps, 2, "the one under way, then the next seek's");
    assert_eq!(queued(&shared), [5.0]);
}

#[test]
fn a_frame_of_a_seek_let_go_of_already_is_never_made() {
    let (shared, time) = stepped();
    let converting = spawned(&shared);
    shared.slow_converting(MAKING);
    let before = shared.serial();
    let serial = shared.new_serial();
    shared.reset_queues(serial);
    let watch = converting.watch();
    let at_work = giving_apart(|| watch.making());
    let (_, steps) = stepping(&shared, &time, MAKING, at_work, || {
        assert!(converting.convert(job(0.0, before)));
        converting.wait();
    });
    assert_eq!((steps, shared.made_apart()), (0, 0), "unmade");
    assert!(queued(&shared).is_empty());
}

#[test]
fn let_go_of_it_queues_the_frame_its_making_first() {
    let (shared, time) = stepped();
    let converting = spawned(&shared);
    shared.slow_converting(MAKING);
    assert!(converting.convert(job(0.0, shared.serial())));
    let watch = converting.watch();
    // Its decoder thread is at work till it lets it go.
    let at_work = || 1 + usize::from(!watch.stopped());
    let (_, steps) = stepping(&shared, &time, MAKING, at_work, || drop(converting));
    assert_eq!(steps, 1);
    assert_eq!(queued(&shared), [0.0]);
}

#[test]
fn another_thread_sees_a_frame_being_made_whether_one_waits_for_it_and_its_let_go() {
    let (shared, time) = stepped();
    let converting = spawned(&shared);
    let watch = converting.watch();
    assert_eq!(watch.making(), (false, false), "given none");
    shared.slow_converting(MAKING);
    assert!(converting.convert(job(0.0, shared.serial())));
    assert_eq!(watch.making(), (true, false));
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| converting.wait());
        crate::testing::until(|| watch.making().1);
        crate::testing::until(|| shared.taking());
        time.step(MAKING);
        waiting.join().unwrap();
    });
    assert_eq!(watch.making(), (false, false), "made");
    assert!(!watch.stopped());
    drop(converting);
    assert!(watch.stopped());
}

#[test]
fn a_frame_comes_out_as_often_as_the_slower_of_decoding_and_making_its_picture_takes() {
    let (shared, time) = stepped();
    let converting = spawned(&shared);
    let each = Duration::from_millis(30);
    shared.slow_converting(each);
    let watch = converting.watch();
    let at_work = giving_apart(|| watch.making());
    let (_, steps) = stepping(&shared, &time, each, at_work, || {
        for &pts in &times(10) {
            // Decoding it.
            shared.take(each);
            assert!(converting.convert(job(pts, shared.serial())));
        }
        converting.wait();
    });
    // Each frame's picture made as the next decodes: 11 steps, not 20.
    assert_eq!(steps, 11);
    assert_eq!(queued(&shared), times(10));
}

#[test]
fn a_thread_that_panics_says_why_and_never_holds_its_decoder_up() {
    let shared = shared();
    let converting = spawned(&shared);
    shared.panic_converting();
    assert!(converting.convert(job(0.0, shared.serial())));
    converting.wait();
    assert_eq!(converting.in_flight(), 0);
    assert_eq!(converting.watch().making(), (false, false), "gone");
    assert!(!converting.convert(job(0.04, shared.serial())), "gone");
    assert!(queued(&shared).is_empty());
    let error = shared.error().unwrap();
    assert!(error.contains("panicking for a test"), "{error}");
}

#[test]
fn it_says_what_it_converts_to_the_block_its_decoder_thread_follows() {
    use ffmpeg::util::color::{Primaries, TransferCharacteristic};

    use crate::media::picture::{Offered, SharedTone};

    let block = SharedTone::default();
    let shared = shared();
    let (follows, given) = (block.clone(), shared.clone());
    // Started from a player's decoder thread.
    let converting = std::thread::spawn(move || {
        follows.follow();
        spawned(&given)
    })
    .join()
    .unwrap();
    let mut job = job(0.0, shared.serial());
    let mut frame = frame::Video::new(ffmpeg::format::Pixel::YUV420P10LE, 64, 36);
    for index in 0..3 {
        if let Some((plane, _)) = ffmpeg_safe::plane_mut(&mut frame, index) {
            plane.fill(0x02);
        }
    }
    frame.set_color_transfer_characteristic(TransferCharacteristic::SMPTE2084);
    frame.set_color_primaries(Primaries::BT2020);
    job.frame = frame;
    assert!(converting.convert(job));
    converting.wait();
    assert_eq!(queued(&shared), [0.0]);
    assert_eq!(block.offered(), Offered::Hdr);
}
