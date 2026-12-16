use super::*;
use crate::media::decoder::video::tests::video;
use crate::media::decoder::video::{Threading, setup_of};
use crate::testing::fixture;
#[cfg(target_os = "macos")]
use crate::testing::until;

/// A twin decoding `clip`'s picture, with the player it decodes for and
/// the clip's packets.
fn twin_of(clip: &str) -> (Twin, Arc<Shared>, Vec<ffmpeg::Packet>) {
    let (stream, packets) = video(&fixture(clip));
    let shared = Arc::new(Shared::new(None, 1.0));
    let setup = setup_of(&stream, Threading::Playback);
    let twin = spawn(stream.parameters.clone(), setup, shared.clone(), clip, 6).unwrap();
    (twin, shared, packets)
}

#[test]
fn where_it_cant_decode_on_the_gpu_its_gone_taking_nothing() {
    // FFV1, which no GPU decodes.
    let (twin, shared, packets) = twin_of("clip-hdr10.mkv");
    let seen = twin.seen();
    assert!(!twin.opened());
    assert_eq!(seen.changes(), 1, "gone, having taken nothing");
    assert!(!seen.at_work());
    assert!(!twin.give(Job::Packet {
        packet: packets[0].clone(),
        left_out: false,
    }));
    assert!(twin.take().is_none());
    assert!(twin.idle());
    assert_eq!(shared.error(), None, "the player plays on");
}

#[cfg(target_os = "macos")]
#[test]
fn one_that_panics_fails_its_player_saying_why() {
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
    use crate::media::decoder::tests::stepped_shared;

    let (stream, packets) = video(&fixture("clip-ip.mkv"));
    let (shared, time) = stepped_shared();
    let each = std::time::Duration::from_millis(10);
    shared.slow_decoding(each);
    // Decoding one frame ahead.
    let setup = setup_of(&stream, Threading::Playback);
    let twin = spawn(stream.parameters.clone(), setup, shared.clone(), "test", 1).unwrap();
    let seen = twin.seen();
    assert!(twin.opened());
    assert!(!seen.at_work(), "given nothing");
    for packet in &packets[..3] {
        assert!(twin.give(Job::Packet {
            packet: packet.clone(),
            left_out: false,
        }));
    }
    until(|| shared.taking());
    assert!(seen.at_work(), "decoding");
    assert_eq!(seen.changes(), 1, "the packet taken");
    time.step(each);
    until(|| !seen.at_work());
    assert_eq!(seen.changes(), 2, "and decoded");
    assert_eq!(twin.waiting(), 2, "no room");
    assert!(matches!(twin.take(), Some(Out::Frame(_))));
    assert!(seen.at_work(), "room for one more");
    until(|| shared.taking());
    time.step(each);
    until(|| !seen.at_work());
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
