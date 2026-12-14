use super::*;
use crate::media::decoder::video::tests::video;
use crate::media::decoder::video::{Threading, setup_of};
use crate::testing::fixture;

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
    assert!(!twin.opened());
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
