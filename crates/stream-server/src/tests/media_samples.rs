//! Files put in `ignore/`.

use super::tests::opened;
use super::*;
use std::sync::Arc;

/// A video's frames are taken as interlaced as its stream's field order
/// says: progressive ones aren't, broadcast MPEG-2's, top field first, are.
#[test]
fn reads_whether_a_videos_frames_are_interlaced() {
    let (input, index) = opened("clip.mp4");
    assert!(!video_info(&input.stream(index).unwrap()).interlaced);
    let Some(path) = crate::tests::ignored("subtitles/scte20.ts") else {
        return;
    };
    let input = open(&Source::File(path), Arc::default()).unwrap();
    let stream = input.streams().best(Type::Video).unwrap();
    assert!(video_info(&stream).interlaced);
}
