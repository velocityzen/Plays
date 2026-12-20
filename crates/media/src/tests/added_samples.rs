//! Files added on Apple's HLS stream in `ignore/`.

use super::*;
use crate::testing::defined_hls;

/// An HLS playlist of sound on disk is added as its sound, Plays reading
/// it, as it plays one.
#[test]
fn an_hls_playlist_of_sound_adds_its_sound() {
    let Some(defined) = defined_hls("added apple sound", "a1", "main") else {
        return;
    };
    let tracks = tracks(&defined, TrackKind::Audio, None).unwrap();
    let kinds: Vec<_> = tracks
        .iter()
        .map(|track| (track.kind, track.codec.as_str()))
        .collect();
    assert_eq!(kinds, [(TrackKind::Audio, "aac")]);
}
