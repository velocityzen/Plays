//! Files put in `ignore/`.

use super::tests::keyframe_read_from;
use super::*;

/// Sought from a time, the picture of FFmpeg's MPEG-TS sample, which
/// FFmpeg seeks by its packets' times alone, is read from its keyframe at
/// or before the time: between keyframes, just before one, past the last;
/// before the first, from that.
#[test]
fn from_a_time_an_mpeg_ts_files_picture_is_read_from_its_keyframe_by_then() {
    let Some(path) = crate::tests::ignored("subtitles/scte20.ts") else {
        return;
    };
    // Its keyframes show at 1.72, 3.22, 4.72, 6.22 and 7.73 s.
    for (time, key) in [
        (2.72, 1.72),
        (3.2, 1.72),
        (3.5, 3.22),
        (5.5, 4.72),
        (7.72, 6.22),
        (8.2, 7.73),
        (1.72, 1.72),
        // As good as at one, for times rounded.
        (3.2215, 3.22),
        (1.0, 1.72),
        (0.0, 1.72),
    ] {
        let read = keyframe_read_from(&path, Start::Time(time));
        assert!((read - key).abs() < 0.01, "from {time} s: {read} s");
    }
}
