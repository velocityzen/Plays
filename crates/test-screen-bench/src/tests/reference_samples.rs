//! Files put in `ignore/`.

use super::tests::folder;
use super::*;
use std::path::PathBuf;
use test_skipped::Need;

/// The real 4K clip the benchmark plays first, where it's been put.
fn real_clip() -> Option<PathBuf> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../ignore/bench/Test Jellyfin 4K AVC 40M.mp4");
    if !path.exists() {
        test_skipped::skip(
            Need::Assets,
            "ignore/bench/Test Jellyfin 4K AVC 40M.mp4 isn't there",
        );
        return None;
    }
    Some(path)
}

#[test]
fn a_clip_decodes_to_its_frames_and_is_kept() {
    let Some(path) = real_clip() else { return };
    let folder = folder("real");
    let clip = load(&path, &folder).unwrap();
    // 29.95 s at 60 frames a second, a keyframe every 0.2 s.
    assert_eq!(clip.frames.len(), 1797);
    assert!((clip.aspect - 16.0 / 9.0).abs() < 1e-9, "{}", clip.aspect);
    assert!(
        clip.frames
            .windows(2)
            .all(|pair| pair[0].time < pair[1].time)
    );
    let keyframes = clip.keyframes();
    assert!(keyframes[0]);
    assert_eq!(keyframes.iter().filter(|&&key| key).count(), 150);
    let kept: Vec<_> = fs::read_dir(&folder).unwrap().collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(load(&path, &folder).unwrap(), clip);
    let _ = fs::remove_dir_all(folder);
}
