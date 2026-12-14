use super::*;
use crate::media::decoder::StreamInfo;
use crate::media::decoder::video::tests::video;
use crate::testing::{fixture, until};

/// How many frames the twins of tests decode ahead of those taken.
const AHEAD: usize = 6;

/// A twin decoding `clip`'s picture, with its packets.
fn twin_of(clip: &str) -> (Twin, Arc<Shared>, StreamInfo, Vec<Packet>) {
    let (stream, packets) = video(&fixture(clip));
    let shared = Arc::new(Shared::new(None, 1.0));
    let twin = Twin::spawn(stream.parameters.clone(), shared.clone(), clip, AHEAD).unwrap();
    (twin, shared, stream, packets)
}

/// Each frame out of `twin`, by its number at 25 fps, and each run's end,
/// `None`, till `ends` runs have ended.
#[cfg(target_os = "macos")]
fn outs(twin: &Twin, stream: &StreamInfo, ends: usize) -> Vec<Option<i64>> {
    let time_base = f64::from(stream.time_base);
    let mut got: Vec<Option<i64>> = Vec::new();
    while got.iter().filter(|out| out.is_none()).count() < ends {
        let seen = crate::testing::changes();
        match twin.take() {
            Some(Out::Frame(frame)) => {
                let time = frame.timestamp().unwrap() as f64 * time_base;
                got.push(Some((time * 25.0).round() as i64));
            }
            Some(Out::Ended) => got.push(None),
            None => crate::testing::changed_since(seen),
        }
    }
    got
}

/// The numbers of frames `from` to `to`, then a run's end.
#[cfg(target_os = "macos")]
fn run(from: i64, to: i64) -> Vec<Option<i64>> {
    (from..to).map(Some).chain([None]).collect()
}

#[cfg(target_os = "macos")]
fn give(twin: &Twin, packets: &[Packet]) {
    for packet in packets {
        let packet = packet.clone();
        assert!(twin.give(Job::Packet {
            packet,
            left_out: false,
        }));
    }
}

#[cfg(target_os = "macos")]
#[test]
fn it_decodes_each_run_it_is_given_to_its_end_its_frames_in_turn() {
    // With frames that show after others that follow them, and without.
    for clip in ["clip.mp4", "clip-ip.mkv"] {
        let (twin, _, stream, packets) = twin_of(clip);
        for packets in packets.chunks(25) {
            give(&twin, packets);
            assert!(twin.give(Job::End));
        }
        let mut expected = run(0, 25);
        expected.extend(run(25, 50));
        assert_eq!(outs(&twin, &stream, 2), expected, "{clip}");
        assert!(twin.idle(), "{clip}");
    }
}

#[cfg(target_os = "macos")]
#[test]
fn it_decodes_no_more_than_so_many_frames_past_those_taken() {
    let (twin, _, _, packets) = twin_of("clip-ip.mkv");
    let watch = twin.watch();
    give(&twin, &packets[..25]);
    // Done with what it may do.
    until(|| !watch.at_work());
    assert_eq!(twin.frames_out(), AHEAD, "and no more");
    assert_eq!(twin.waiting(), 25 - AHEAD, "the packets waiting with them");
    assert!(matches!(twin.take(), Some(Out::Frame(_))));
    until(|| !watch.at_work());
    assert_eq!(twin.frames_out(), AHEAD, "one more");
    assert_eq!(twin.waiting(), 24 - AHEAD);
}

#[cfg(target_os = "macos")]
#[test]
fn it_is_at_work_while_it_decodes_or_has_room_for_a_packet_given() {
    use crate::media::decoder::tests::stepped_shared;

    let (stream, packets) = video(&fixture("clip-ip.mkv"));
    let (shared, time) = stepped_shared();
    let each = std::time::Duration::from_millis(10);
    shared.slow_decoding(each);
    // Decoding one frame ahead.
    let twin = Twin::spawn(stream.parameters.clone(), shared.clone(), "test", 1).unwrap();
    let watch = twin.watch();
    assert!(!watch.at_work(), "given nothing");
    give(&twin, &packets[..3]);
    until(|| shared.taking());
    assert!(watch.at_work(), "decoding");
    assert_eq!(watch.changes(), 1, "the packet taken");
    time.step(each);
    until(|| !watch.at_work());
    assert_eq!(watch.changes(), 2, "and decoded");
    assert_eq!((twin.frames_out(), twin.waiting()), (1, 2), "no room");
    assert!(matches!(twin.take(), Some(Out::Frame(_))));
    assert!(watch.at_work(), "room for one more");
    until(|| shared.taking());
    time.step(each);
    until(|| !watch.at_work());
    assert_eq!(watch.changes(), 4);
}

#[cfg(target_os = "macos")]
#[test]
fn nothing_of_what_it_was_given_before_its_let_go_of_comes_out() {
    // The frames held back to show after others go too.
    let (twin, _, stream, packets) = twin_of("clip.mp4");
    give(&twin, &packets[..10]);
    until(|| twin.frames_out() >= 3);
    twin.let_go();
    assert_eq!((twin.waiting(), twin.frames_out()), (0, 0));
    give(&twin, &packets[25..]);
    assert!(twin.give(Job::End));
    assert_eq!(outs(&twin, &stream, 1), run(25, 50));
}

#[test]
fn where_it_cant_decode_on_the_gpu_its_gone_taking_nothing() {
    // FFV1, which no GPU decodes.
    let (twin, _, _, packets) = twin_of("clip-hdr10.mkv");
    let watch = twin.watch();
    until(|| twin.gone());
    assert_eq!(watch.changes(), 1, "gone, having taken nothing");
    assert!(!twin.give(Job::Packet {
        packet: packets[0].clone(),
        left_out: false,
    }));
    assert!(!twin.give(Job::End));
    assert!(twin.take().is_none());
    assert!(twin.idle());
    assert_eq!(twin.waiting(), 0);
    assert!(!watch.at_work());
}

#[cfg(target_os = "macos")]
#[test]
fn one_that_panics_says_why_and_is_gone() {
    let (twin, shared, _, packets) = twin_of("clip-ip.mkv");
    shared.panic_twin();
    give(&twin, &packets[..1]);
    until(|| twin.gone());
    let error = shared.error().unwrap_or_default();
    assert!(error.contains("panicking for a test"), "{error}");
    assert!(twin.idle(), "none waits on it");
}

#[cfg(target_os = "macos")]
#[test]
fn let_go_of_with_its_frames_waiting_to_be_taken_it_stops_at_once() {
    let (twin, _, _, packets) = twin_of("clip-ip.mkv");
    give(&twin, &packets[..25]);
    let watch = twin.watch();
    until(|| twin.frames_out() == AHEAD);
    let before = watch.changes();
    drop(twin);
    // Gone, and none of the packets waiting taken.
    assert_eq!(watch.changes(), before + 1);
}

#[test]
fn each_decoder_decodes_as_many_frames_ahead_as_so_many_bytes_hold() {
    assert_eq!(frames_ahead(3840, 2160, None), 21, "4K, 8 bits a sample");
    assert_eq!(frames_ahead(3840, 2160, Some(8)), 21);
    assert_eq!(frames_ahead(3840, 2160, Some(10)), 10);
    // Small frames, or none said, no more than so many; big, no fewer.
    assert_eq!(frames_ahead(1920, 1080, None), 60);
    assert_eq!(frames_ahead(160, 120, None), 60);
    assert_eq!(frames_ahead(0, 0, None), 60);
    assert_eq!(frames_ahead(-1, 2160, None), 60);
    assert_eq!(frames_ahead(7680, 4320, Some(10)), 6);
}

#[test]
fn a_streams_frames_ahead_are_counted_by_its_size_and_samples() {
    let (small, _) = video(&fixture("clip.mp4"));
    assert_eq!(most_ahead(&small.parameters), 60);
    // The Jellyfin 4K clips, where they've been put in `ignore/bench`.
    let bench = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ignore/bench");
    let clip = bench.join("Test Jellyfin 4K HEVC 8bit 40M.mp4");
    if !clip.exists() {
        eprintln!("skipped: {} isn't there", clip.display());
        return;
    }
    let (four_k, _) = video(&clip);
    assert_eq!(most_ahead(&four_k.parameters), 21);
}
