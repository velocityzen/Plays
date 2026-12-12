use super::tests::{every_step, seeks_show_their_own_frames, video};
use crate::testing::ignored;

/// HEVC whose keyframes after its first, an IDR, are CRAs, each with
/// leading pictures that refer to the GOP before it: seeks back and forth
/// across them, from each to each, show only frames of where they land, as
/// software decodes them from there, and keep the decoder as it was, their
/// leading pictures passed over.
#[test]
fn seeks_back_and_forth_across_hevcs_idr_and_cras_keep_the_decoder_and_show_nothing_from_before() {
    let Some(path) = ignored("4K60p.mov") else {
        return;
    };
    let (stream, packets) = video(&path);
    let keys: Vec<usize> = (0..packets.len())
        .filter(|&at| packets[at].is_key())
        .take(3)
        .collect();
    assert_eq!(keys.len(), 3);
    let kept = seeks_show_their_own_frames(&stream, &packets, &keys, &every_step(keys.len()), 10);
    if cfg!(target_os = "macos") {
        assert!(kept.iter().all(|&kept| kept), "{kept:?}");
    }
}
