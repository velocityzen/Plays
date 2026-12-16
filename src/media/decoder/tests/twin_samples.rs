//! Files put in `ignore/`.

use super::*;
use crate::media::decoder::video::tests::video;
use crate::testing::ignored;

#[test]
fn a_4k_streams_frames_ahead_are_fewer_for_its_size() {
    let Some(clip) = ignored("bench/Test Jellyfin 4K HEVC 8bit 40M.mp4") else {
        return;
    };
    let (four_k, _) = video(&clip);
    assert_eq!(most_ahead(&four_k.parameters), 21);
}
