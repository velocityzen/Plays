use super::*;
use crate::media::decoder::MediaInfo;

/// A player's shared state, its queue started for its seek.
fn shared() -> Arc<Shared> {
    let shared = Arc::new(Shared::new(None, 1.0));
    shared.set_info(MediaInfo::default());
    shared.reset_queues(shared.serial());
    shared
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

/// Wait till `converting` is let go of: told to stop.
fn until_stopping(control: &Control) {
    let mut slot = control.slot.lock();
    while !slot.stop {
        control.changed.wait(&mut slot);
    }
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

#[test]
fn the_frame_being_made_counts_as_queued_till_it_is() {
    let shared = shared();
    let converting = spawned(&shared);
    shared.convert_gate().hold();
    assert_eq!(converting.in_flight(), 0);
    assert!(converting.convert(job(0.0, shared.serial())));
    shared.convert_gate().until_waiting(1);
    assert_eq!((converting.in_flight(), queued(&shared).len()), (1, 0));
    shared.convert_gate().open();
    converting.wait();
    assert_eq!((converting.in_flight(), queued(&shared).len()), (0, 1));
}

#[test]
fn the_next_frame_decodes_while_the_one_before_is_made() {
    let shared = shared();
    let converting = spawned(&shared);
    shared.convert_gate().hold();
    shared.convert_gate().keep_this_thread_out();
    for (made, &pts) in times(10).iter().enumerate() {
        // Given at once, the one before made.
        assert!(converting.convert(job(pts, shared.serial())));
        // Here, the next is decoded while this one waits to be made.
        shared.convert_gate().until_waiting(1);
        assert_eq!((converting.in_flight(), queued(&shared).len()), (1, made));
        shared.convert_gate().let_through(1);
    }
    converting.wait();
    assert_eq!(queued(&shared), times(10));
}

#[test]
fn a_seek_while_a_frame_is_made_lets_it_go_and_the_next_seeks_come() {
    let shared = shared();
    let converting = spawned(&shared);
    shared.convert_gate().hold();
    let before = shared.serial();
    assert!(converting.convert(job(0.0, before)));
    shared.convert_gate().until_waiting(1);
    let serial = shared.new_serial();
    shared.reset_queues(serial);
    shared.convert_gate().open();
    // Given once that one's let go of.
    assert!(converting.convert(job(5.0, serial)));
    converting.wait();
    assert_eq!(queued(&shared), [5.0]);
}

#[test]
fn a_frame_of_a_seek_let_go_of_already_is_never_made() {
    let shared = shared();
    let converting = spawned(&shared);
    shared.convert_gate().shut();
    let before = shared.serial();
    let serial = shared.new_serial();
    shared.reset_queues(serial);
    assert!(converting.convert(job(0.0, before)));
    converting.wait();
    assert_eq!(shared.error(), None, "unmade");
    assert!(queued(&shared).is_empty());
}

#[test]
fn let_go_of_it_queues_the_frame_its_making_first() {
    let shared = shared();
    let converting = spawned(&shared);
    shared.convert_gate().hold();
    assert!(converting.convert(job(0.0, shared.serial())));
    shared.convert_gate().until_waiting(1);
    // Let go of while it's made, on a thread of its own, as that waits.
    let control = converting.control.clone();
    let letting_go = std::thread::spawn(move || drop(converting));
    until_stopping(&control);
    shared.convert_gate().open();
    letting_go.join().unwrap();
    assert_eq!(queued(&shared), [0.0]);
}

#[test]
fn a_thread_that_panics_says_why_and_never_holds_its_decoder_up() {
    let shared = shared();
    let converting = spawned(&shared);
    shared.panic_converting();
    assert!(converting.convert(job(0.0, shared.serial())));
    converting.wait();
    assert_eq!(converting.in_flight(), 0);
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
