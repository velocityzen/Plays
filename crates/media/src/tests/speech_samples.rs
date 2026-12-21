//! Speech heard in Apple's HLS stream in `ignore/`.

use std::sync::atomic::AtomicBool;

use super::*;
use crate::testing::defined_hls;

/// The sound of an HLS playlist on disk is heard all through, Plays
/// reading it, as it plays one.
#[test]
fn hears_the_sound_of_an_hls_playlist_all_through() {
    let Some(defined) = defined_hls("speech apple sound", "a1", "main") else {
        return;
    };
    // Its timestamps start at 9.956 s.
    let speech = hear(&defined, 0, 9.956, &AtomicBool::new(false)).unwrap();
    let heard = speech.scores.len() as f64 * FRAME;
    assert!((29.0..31.0).contains(&heard), "{heard} s heard");
}
