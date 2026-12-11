use std::path::PathBuf;

use skipped::Need;

use super::*;

/// A folder of its own for the test `name`, empty.
fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("screen-bench-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder
}

fn made() -> Clip {
    Clip {
        aspect: 16.0 / 9.0,
        frames: (0..3)
            .map(|index| Frame {
                time: f64::from(index) / 24.0,
                keyframe: index == 0,
                thumb: Thumb([index as u8; CELLS]),
            })
            .collect(),
    }
}

/// The real 4K clip the benchmark plays first, where it's been put.
fn real_clip() -> Option<PathBuf> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../ignore/bench/Test Jellyfin 4K AVC 40M.mp4");
    if !path.exists() {
        skipped::skip(
            Need::Assets,
            "ignore/bench/Test Jellyfin 4K AVC 40M.mp4 isn't there",
        );
        return None;
    }
    Some(path)
}

#[test]
fn a_part_of_the_way_is_the_frame_showing_then() {
    let clip = made();
    assert_eq!(clip.frame_at(0.0), 0);
    assert_eq!(clip.frame_at(0.5), 1);
    assert_eq!(clip.frame_at(0.49), 0);
    assert_eq!(clip.frame_at(1.0), 2);
    assert_eq!(clip.frame_at(7.0), 2);
    assert_eq!(clip.frame_at(-1.0), 0);
    let empty = Clip {
        aspect: 1.0,
        frames: Vec::new(),
    };
    assert_eq!(empty.frame_at(0.5), 0);
}

/// Frames a second apart, a keyframe every third.
fn keyed() -> Clip {
    Clip {
        aspect: 1.0,
        frames: (0..10)
            .map(|index| Frame {
                time: f64::from(index),
                keyframe: index % 3 == 0,
                thumb: Thumb([0; CELLS]),
            })
            .collect(),
    }
}

#[test]
fn skips_land_on_the_keyframe_at_or_after_their_aim() {
    let clip = keyed();
    assert_eq!(clip.skipped_to(0.0, 1.0, 1), Some(3.0));
    assert_eq!(clip.skipped_to(0.0, 3.0, 1), Some(3.0));
    assert_eq!(clip.skipped_to(0.0, 1.0, 3), Some(9.0));
    assert_eq!(clip.skipped_to(4.0, 0.0, 0), Some(4.0));
}

#[test]
fn skips_past_the_last_keyframe_land_nowhere() {
    let clip = keyed();
    assert_eq!(clip.skipped_to(0.0, 1.0, 4), None);
    assert_eq!(clip.skipped_to(9.5, 0.1, 1), None);
    assert_eq!(made().skipped_to(0.0, 1.0, 1), None);
}

#[test]
fn a_clip_lasts_from_its_first_frame_to_its_last() {
    assert!((made().duration() - 2.0 / 24.0).abs() < 1e-9);
    let empty = Clip {
        aspect: 1.0,
        frames: Vec::new(),
    };
    assert_eq!(empty.duration(), 0.0);
}

#[test]
fn a_clips_frame_rate_is_its_frames_over_how_long_it_lasts() {
    assert!((made().frame_rate().unwrap() - 24.0).abs() < 1e-9);
    let one = Clip {
        aspect: 1.0,
        frames: made().frames[..1].to_vec(),
    };
    assert_eq!(one.frame_rate(), None);
    let empty = Clip {
        aspect: 1.0,
        frames: Vec::new(),
    };
    assert_eq!(empty.frame_rate(), None);
}

/// 40 frames, ten a second: the first 20 a still shot, the rest each
/// unlike the one before.
fn shot_then_busy() -> Clip {
    let stripe = |column: usize| {
        let mut cells = [20; CELLS];
        for row in 0..ROWS {
            cells[row * COLUMNS + column] = 200;
            cells[row * COLUMNS + (column + 7) % COLUMNS] = 90 + 10 * row as u8;
        }
        Thumb(cells)
    };
    Clip {
        aspect: 16.0 / 9.0,
        frames: (0..40u32)
            .map(|index| Frame {
                time: f64::from(index) / 10.0,
                keyframe: index % 10 == 0,
                thumb: stripe(if index < 20 {
                    0
                } else {
                    1 + index as usize % 15
                }),
            })
            .collect(),
    }
}

#[test]
fn the_busiest_stretch_starts_where_most_frames_tell_from_the_one_before() {
    let clip = shot_then_busy();
    let from = clip.busiest(1.0, 0.0, 1.0);
    assert!((from - 2.0 / 3.9).abs() < 1e-9, "{from}");
}

#[test]
fn the_busiest_stretch_keeps_within_where_its_asked() {
    let clip = shot_then_busy();
    // Ending by halfway, it can only be in the still shot: where it's
    // asked from.
    assert_eq!(clip.busiest(1.0, 0.1, 0.5), 0.1);
    // From where none fits, nor does it.
    assert_eq!(clip.busiest(1.0, 0.8, 1.0), 0.8);
    assert_eq!(clip.busiest(10.0, 0.0, 1.0), 0.0);
    assert_eq!(clip.busiest(0.0, 0.3, 1.0), 0.3);
    let empty = Clip {
        aspect: 1.0,
        frames: Vec::new(),
    };
    assert_eq!(empty.busiest(1.0, 0.2, 1.0), 0.2);
}

#[test]
fn frames_kept_read_back_the_same() {
    let folder = folder("kept");
    let file = folder.join("clip.frames");
    write(&made(), &file).unwrap();
    assert_eq!(read(&file).unwrap(), made());
    let _ = fs::remove_dir_all(folder);
}

#[test]
fn a_file_that_isnt_frames_isnt_read() {
    let folder = folder("broken");
    let file = folder.join("clip.frames");
    fs::write(&file, b"something else").unwrap();
    assert!(read(&file).is_err());
    write(&made(), &file).unwrap();
    let whole = fs::read(&file).unwrap();
    fs::write(&file, &whole[..whole.len() - 1]).unwrap();
    assert!(read(&file).is_err());
    let mut longer = whole.clone();
    longer.push(0);
    fs::write(&file, longer).unwrap();
    assert!(read(&file).is_err());
    assert!(read(&folder.join("none.frames")).is_err());
    let _ = fs::remove_dir_all(folder);
}

#[test]
fn frames_kept_are_read_rather_than_decoded() {
    let folder = folder("cached");
    // Not a video: decoding it would fail.
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    write(&made(), &kept_file(&path, &folder).unwrap()).unwrap();
    assert_eq!(load(&path, &folder).unwrap(), made());
    let _ = fs::remove_dir_all(folder);
}

#[test]
fn what_isnt_a_video_fails_to_decode() {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let err = decode(&manifest.join("Cargo.toml")).unwrap_err();
    assert!(err.contains("Cargo.toml"), "{err}");
    assert!(decode(&manifest.join("none.mp4")).is_err());
    assert!(load(&manifest.join("none.mp4"), &folder("missing")).is_err());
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
