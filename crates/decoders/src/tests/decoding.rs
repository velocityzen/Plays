use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use ffmpeg::{Rational, codec};

use super::*;
use crate::is_hardware_frame;
use crate::pool::{Policy, Pool};
use crate::testing::{av1_clip, clip, fixture, mjpeg_clip, packets, setup, without_its_gpu};

/// How many frames the threads of tests decode ahead of those taken.
const AHEAD: usize = 6;

/// Told nothing.
struct Quiet;

impl Watch for Quiet {}

/// Software options, `max_ahead` frames ahead.
fn options(max_ahead: usize) -> Options {
    Options {
        max_ahead,
        in_memory: false,
        gpu_only: false,
        playing: false,
    }
}

/// Decoding the stream of `parameters` as `options` say, in software where
/// `hardware` doesn't ask for the GPU, telling `watch`.
fn spawned(
    parameters: &codec::Parameters,
    time_base: Rational,
    hardware: bool,
    options: Options,
    watch: Arc<dyn Watch>,
) -> Decoding {
    let parameters = parameters.clone();
    let open = move || {
        let setup = setup(&parameters, time_base);
        Decoder::open(&Pool::new(Policy::NONE), &parameters, hardware, setup).ok()
    };
    Decoding::spawn("test", open, options, watch).unwrap()
}

/// Decoding the fixture `name`'s picture in software, `AHEAD` frames ahead.
fn decoding_of(name: &str) -> (Decoding, Rational, Vec<Packet>) {
    let (parameters, time_base, packets) = packets(&fixture(name));
    let decoding = spawned(
        &parameters,
        time_base,
        false,
        options(AHEAD),
        Arc::new(Quiet),
    );
    (decoding, time_base, packets)
}

fn give(decoding: &Decoding, packets: &[Packet]) {
    for packet in packets {
        let packet = packet.clone();
        assert!(decoding.give(Job::Packet {
            packet,
            left_out: false,
        }));
    }
}

/// Each frame out, by its number at 25 fps, and each end, `None`, till
/// `ends` have come out.
fn outs(decoding: &Decoding, time_base: Rational, ends: usize) -> Vec<Option<i64>> {
    let mut got = Vec::new();
    while got
        .iter()
        .filter(|out: &&Option<i64>| out.is_none())
        .count()
        < ends
    {
        match decoding.next_out().expect("more to come") {
            Out::Frame(frame) => {
                let time = frame.timestamp().unwrap() as f64 * f64::from(time_base);
                got.push(Some((time * 25.0).round() as i64));
            }
            Out::Ended => got.push(None),
        }
    }
    got
}

/// Frames `from` to `to`, then their end.
fn run(from: i64, to: i64) -> Vec<Option<i64>> {
    (from..to).map(Some).chain([None]).collect()
}

/// Wait till the thread does nothing more for now: it's given nothing, or
/// has as many frames out as it decodes ahead. Says how many packets wait
/// then, and how many frames are out.
pub(super) fn settled(decoding: &Decoding) -> (usize, usize) {
    let control = &decoding.control;
    let mut state = control.state.lock();
    while state.stage == Stage::Decoding
        || (state.stage != Stage::Gone
            && !(state.jobs.is_empty() || state.frames_out() >= control.max_ahead))
    {
        control.changed.wait(&mut state);
    }
    (state.jobs.len(), state.frames_out())
}

#[test]
fn it_decodes_each_run_it_is_given_to_its_end_its_frames_in_turn() {
    // With frames that show after others that follow them, and without.
    for clip in ["clip.mp4", "clip-ip.mkv"] {
        let (decoding, time_base, packets) = decoding_of(clip);
        assert!(decoding.wait_until_open());
        for packets in packets.chunks(25) {
            give(&decoding, packets);
            assert!(decoding.give(Job::End));
        }
        let mut expected = run(0, 25);
        expected.extend(run(25, 50));
        assert_eq!(outs(&decoding, time_base, 2), expected, "{clip}");
        assert!(decoding.is_idle(), "{clip}");
        assert!(decoding.next_out().is_none(), "{clip}: all out");
    }
}

#[test]
fn it_decodes_no_more_than_so_many_frames_past_those_taken() {
    let (decoding, _, packets) = decoding_of("clip-ip.mkv");
    give(&decoding, &packets[..25]);
    assert_eq!(settled(&decoding), (25 - AHEAD, AHEAD));
    assert_eq!(decoding.waiting(), 25 - AHEAD);
    assert!(matches!(decoding.take(), Some(Out::Frame(_))));
    assert_eq!(settled(&decoding), (24 - AHEAD, AHEAD), "one more");
}

#[test]
fn nothing_of_what_it_was_given_before_its_let_go_of_comes_out() {
    // The frames held back to show after others go too.
    let (decoding, time_base, packets) = decoding_of("clip.mp4");
    give(&decoding, &packets[..10]);
    let (_, out) = settled(&decoding);
    assert!(out >= 3, "{out}");
    decoding.clear();
    assert_eq!((decoding.waiting(), decoding.take().is_none()), (0, true));
    give(&decoding, &packets[25..]);
    assert!(decoding.give(Job::End));
    assert_eq!(outs(&decoding, time_base, 1), run(25, 50));
}

#[test]
fn with_no_decoder_its_gone_taking_nothing() {
    let (_, _, packets) = packets(&fixture("clip.mp4"));
    let decoding = Decoding::spawn("test", || None, options(AHEAD), Arc::new(Quiet)).unwrap();
    assert!(!decoding.wait_until_open());
    assert!(decoding.is_finished());
    assert!(!decoding.give(Job::Packet {
        packet: packets[0].clone(),
        left_out: false,
    }));
    assert!(!decoding.give(Job::End));
    assert_eq!(decoding.failure(), None, "it didn't panic");
    assert!(decoding.take().is_none());
    assert!(decoding.next_out().is_none());
    assert!(decoding.is_idle());
    assert_eq!(decoding.waiting(), 0);
}

/// Panics as it decodes a packet, and keeps why it was told it stopped.
#[derive(Default)]
struct Panics(Mutex<Option<String>>);

impl Watch for Panics {
    fn failed(&self, why: &str) {
        *self.0.lock() = Some(why.to_owned());
    }

    fn packet(&self) {
        panic!("panicking for a test");
    }
}

#[test]
fn one_that_panics_says_why_and_is_gone() {
    let (parameters, time_base, packets) = packets(&fixture("clip-ip.mkv"));
    let watch = Arc::new(Panics::default());
    let decoding = spawned(&parameters, time_base, false, options(AHEAD), watch.clone());
    give(&decoding, &packets[..1]);
    assert!(decoding.next_out().is_none());
    assert!(decoding.is_finished());
    let why = watch.0.lock().clone().unwrap_or_default();
    assert!(why.contains("panicking for a test"), "{why}");
    assert_eq!(decoding.failure(), Some(why));
    assert!(decoding.is_idle(), "none waits on it");
}

#[test]
fn let_go_of_with_its_frames_waiting_to_be_taken_it_stops() {
    let (decoding, _, packets) = decoding_of("clip-ip.mkv");
    give(&decoding, &packets[..25]);
    assert_eq!(settled(&decoding), (25 - AHEAD, AHEAD));
    // It joins the thread, which waits for room no more.
    drop(decoding);
}

/// Whether it was told that its decoder went on in software.
#[derive(Default)]
struct Declined(AtomicBool);

impl Watch for Declined {
    fn declined(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[test]
fn one_that_decodes_on_the_gpu_alone_stops_once_its_decoder_goes_on_in_software() {
    let (parameters, time_base, packets) = packets(&av1_clip());
    for gpu_only in [true, false] {
        let decoder = without_its_gpu(&parameters, time_base, true);
        let options = Options {
            gpu_only,
            ..options(packets.len())
        };
        let watch = Arc::new(Declined::default());
        let decoding = Decoding::spawn("test", || Some(decoder), options, watch.clone()).unwrap();
        give(&decoding, &packets);
        assert!(decoding.give(Job::End));
        let mut frames = 0;
        let ended = loop {
            match decoding.next_out() {
                Some(Out::Frame(_)) => frames += 1,
                Some(Out::Ended) => break true,
                None => break false,
            }
        };
        if gpu_only {
            assert!(!ended && decoding.is_finished(), "it stops");
            assert!(frames <= 1, "{frames} frames");
        } else {
            assert!(ended, "it goes on");
            assert_eq!(frames, packets.len(), "in software from its first");
        }
        assert_eq!(watch.0.load(Ordering::Relaxed), gpu_only, "told it stops");
    }
}

#[test]
fn on_the_gpu_its_frames_stay_there_or_come_to_memory_and_count_as_playback_as_asked() {
    let (parameters, time_base, packets) = packets(&clip());
    // Playback counted where its frames stay on the GPU: a frame there says
    // the GPU took the stream, which a VM's VideoToolbox refuses now and
    // then, as one in memory doesn't.
    for (in_memory, playing) in [(false, true), (true, false)] {
        let options = Options {
            in_memory,
            playing,
            ..options(packets.len())
        };
        let pooled = Pool::new(Policy::NONE);
        let open = {
            let (parameters, pooled) = (parameters.clone(), Arc::clone(&pooled));
            move || {
                let setup = setup(&parameters, time_base);
                Decoder::open(&pooled, &parameters, true, setup).ok()
            }
        };
        // Its packets count as playback from when it's started on: it's
        // asked about then, however long it takes.
        let started = Instant::now();
        let decoding = Decoding::spawn("test", open, options, Arc::new(Quiet)).unwrap();
        give(&decoding, &packets);
        assert!(decoding.give(Job::End));
        let Some(Out::Frame(frame)) = decoding.next_out() else {
            panic!("a frame");
        };
        if !is_hardware_frame(&frame) && !in_memory {
            test_skipped::skip(
                test_skipped::Need::Gpu,
                "no GPU here decoded H.264: there's none, or it refused",
            );
            return;
        }
        assert_eq!(is_hardware_frame(&frame), !in_memory);
        assert_eq!(pooled.playing_share(started) > 0.0, playing);
    }
}

#[test]
fn told_to_decode_no_frame_ahead_it_decodes_one_ahead() {
    let (parameters, time_base, packets) = packets(&clip());
    let decoding = spawned(&parameters, time_base, false, options(0), Arc::new(Quiet));
    assert_eq!(decoding.max_ahead(), 1);
    give(&decoding, &packets);
    assert!(decoding.give(Job::End));
    let frames = packets.len() as i64;
    assert_eq!(outs(&decoding, time_base, 1), run(0, frames));
}

#[test]
fn on_the_gpu_alone_one_whose_decoder_opened_in_software_stops_at_once() {
    let (parameters, time_base, packets) = packets(&mjpeg_clip());
    let options = Options {
        gpu_only: true,
        ..options(packets.len())
    };
    let decoding = spawned(&parameters, time_base, true, options, Arc::new(Quiet));
    for packet in packets {
        let job = Job::Packet {
            packet,
            left_out: false,
        };
        decoding.give(job);
    }
    decoding.give(Job::End);
    assert!(decoding.next_out().is_none(), "nothing out");
    assert!(decoding.is_finished() && decoding.is_idle());
}

/// Holds each packet till the test lets it be decoded: says when the
/// thread's at one.
struct Held {
    at: std::sync::mpsc::SyncSender<()>,
    go: Mutex<std::sync::mpsc::Receiver<()>>,
}

impl Watch for Held {
    fn packet(&self) {
        self.at.send(()).unwrap();
        self.go.lock().recv().unwrap();
    }
}

#[test]
fn seen_from_another_thread_it_is_at_work_while_it_decodes_or_can_take_a_packet() {
    let (parameters, time_base, packets) = packets(&fixture("clip-ip.mkv"));
    let (at, at_packet) = std::sync::mpsc::sync_channel(0);
    let (go, held) = std::sync::mpsc::channel();
    let watch = Arc::new(Held {
        at,
        go: Mutex::new(held),
    });
    let decoding = spawned(&parameters, time_base, false, options(2), watch);
    let seen = decoding.seen();
    assert!(!seen.is_working() && seen.changes() == 0, "given nothing");
    // Taken, and decoding.
    give(&decoding, &packets[..3]);
    at_packet.recv().unwrap();
    assert!(seen.is_working());
    assert_eq!(seen.changes(), 1, "taken");
    // Done: each packet a frame out, and once two are, no room.
    go.send(()).unwrap();
    at_packet.recv().unwrap();
    assert_eq!(seen.changes(), 3, "done, and the next taken");
    go.send(()).unwrap();
    assert_eq!(settled(&decoding), (1, 2));
    assert!(!seen.is_working(), "a packet waits, with no room");
    assert_eq!(seen.changes(), 4);
    // Room again, for the last.
    assert!(matches!(decoding.take(), Some(Out::Frame(_))));
    assert!(seen.is_working(), "room for the one waiting");
    at_packet.recv().unwrap();
    go.send(()).unwrap();
    assert_eq!(settled(&decoding), (0, 2));
    assert!(!seen.is_working() && seen.changes() == 6, "all done");
}

#[test]
fn seen_from_another_thread_one_gone_or_let_go_of_is_never_at_work() {
    // With no decoder: gone at once, once.
    let decoding = Decoding::spawn("test", || None, options(AHEAD), Arc::new(Quiet)).unwrap();
    let seen = decoding.seen();
    assert!(!decoding.wait_until_open() && decoding.is_finished());
    assert!(!seen.is_working());
    assert_eq!(seen.changes(), 1, "gone");
    // Let go of with packets waiting for room: stopped, and gone.
    let (decoding, _, packets) = decoding_of("clip-ip.mkv");
    let seen = decoding.seen();
    give(&decoding, &packets[..25]);
    assert_eq!(settled(&decoding), (25 - AHEAD, AHEAD));
    let changes = seen.changes();
    drop(decoding);
    assert!(!seen.is_working(), "a view outlives it");
    assert_eq!(seen.changes(), changes + 1, "gone");
}
