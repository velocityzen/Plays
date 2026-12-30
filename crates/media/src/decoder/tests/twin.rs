use super::*;
use crate::decoder::video::tests::video;
use crate::decoder::video::{Threading, setup_of};
use crate::testing::fixture;
#[cfg(target_os = "macos")]
use crate::testing::{gpu_decodes, until};

/// The pool of this thread.
fn pool() -> Arc<Pool> {
    crate::testing::resources().decoders
}

/// A twin decoding `clip`'s picture, with the player it decodes for and
/// the clip's packets.
fn twin_of(clip: &str) -> (Twin, Arc<Shared>, Vec<ffmpeg::Packet>) {
    let (stream, packets) = video(&fixture(clip));
    let shared = Arc::new(Shared::new(None, 1.0));
    let setup = setup_of(&stream, Threading::Playback);
    let twin = spawn(
        pool(),
        stream.parameters.clone(),
        setup,
        shared.clone(),
        clip,
        6,
    )
    .unwrap();
    (twin, shared, packets)
}

#[test]
fn where_it_cant_decode_on_the_gpu_its_gone_taking_nothing() {
    // FFV1, which no GPU decodes.
    let (twin, shared, packets) = twin_of("clip-hdr10.mkv");
    let seen = twin.seen();
    assert!(!twin.wait_until_open());
    assert_eq!(seen.changes(), 1, "gone, having taken nothing");
    assert!(!seen.is_working());
    assert!(!twin.give(Job::Packet {
        packet: packets[0].clone(),
        left_out: false,
    }));
    assert!(twin.take().is_none());
    assert!(twin.is_idle());
    assert_eq!(shared.error(), None, "the player plays on");
}

#[cfg(target_os = "macos")]
#[test]
fn one_that_panics_fails_its_player_saying_why() {
    if !gpu_decodes() {
        return;
    }
    let (twin, shared, packets) = twin_of("clip-ip.mkv");
    shared.panic_twin();
    assert!(twin.give(Job::Packet {
        packet: packets[0].clone(),
        left_out: false,
    }));
    assert!(twin.next_out().is_none(), "gone");
    let error = shared.error().unwrap_or_default();
    assert!(error.contains("panicking for a test"), "{error}");
}

#[cfg(target_os = "macos")]
#[test]
fn it_is_at_work_while_it_decodes_or_has_room_for_a_packet_given() {
    use crate::decoder::tests::stepped_shared;

    if !gpu_decodes() {
        return;
    }
    let (stream, packets) = video(&fixture("clip-ip.mkv"));
    let (shared, time) = stepped_shared();
    let each = std::time::Duration::from_millis(10);
    shared.slow_decoding(each);
    // Decoding one frame ahead.
    let setup = setup_of(&stream, Threading::Playback);
    let twin = spawn(
        pool(),
        stream.parameters.clone(),
        setup,
        shared.clone(),
        "test",
        1,
    )
    .unwrap();
    let seen = twin.seen();
    assert!(twin.wait_until_open());
    assert!(!seen.is_working(), "given nothing");
    for packet in &packets[..3] {
        assert!(twin.give(Job::Packet {
            packet: packet.clone(),
            left_out: false,
        }));
    }
    until(|| shared.taking());
    assert!(seen.is_working(), "decoding");
    assert_eq!(seen.changes(), 1, "the packet taken");
    time.step(each);
    until(|| !seen.is_working());
    if test_skipped::gpu_refused(shared.refused()) {
        return;
    }
    assert_eq!(seen.changes(), 2, "and decoded");
    assert_eq!(twin.waiting(), 2, "no room");
    assert!(matches!(twin.take(), Some(Out::Frame(_))));
    assert!(seen.is_working(), "room for one more");
    until(|| shared.taking());
    time.step(each);
    until(|| !seen.is_working());
    assert_eq!(seen.changes(), 4);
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
fn a_small_streams_frames_ahead_are_as_many_as_the_most() {
    let (small, _) = video(&fixture("clip.mp4"));
    assert_eq!(most_ahead(&small.parameters), 60);
}
