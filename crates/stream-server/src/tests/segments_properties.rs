use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Frames of copied video, each its time from the one before, in
/// milliseconds, and whether it's a keyframe: as often or as seldom as
/// any, a run of them without one as long as thousands of frames.
#[hegel::composite]
fn frames(tc: &TestCase) -> Vec<(u32, bool)> {
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(3000));
    let most = tc.draw(gs::integers::<u32>().min_value(1).max_value(1000));
    let keys = tc.draw(gs::integers::<u32>().max_value(4000));
    (0..count)
        .map(|_| {
            let after = tc.draw(gs::integers::<u32>().min_value(1).max_value(most));
            let key = keys > 0 && tc.draw(gs::integers::<u32>().max_value(keys)) == 0;
            (after, key)
        })
        .collect()
}

/// However far apart a scan finds keyframes, no segment of copied video
/// is longer than the longest it may be by more than a frame: each starts
/// at a keyframe at least a segment's length after the last, or, cut
/// where none came, at the frame past the longest.
#[hegel::test(test_cases = 60)]
fn copied_video_is_cut_no_longer_than_it_may_be_by_more_than_a_frame(tc: TestCase) {
    let target =
        f64::from(tc.draw(gs::integers::<u32>().min_value(100).max_value(10_000))) / 1000.0;
    let frames = tc.draw(frames());
    let mut timeline = Timeline {
        starts: Vec::new(),
        end: 0.0,
        keyframes: Some((Vec::new(), Domain::Pts)),
        forced: Vec::new(),
    };
    let (mut ms, mut longest_frame) = (0_i64, 0.0_f64);
    let mut keyframes = Vec::new();
    for (n, &(after, key)) in frames.iter().enumerate() {
        // The first frame is where it starts, a keyframe.
        let key = key || n == 0;
        if n > 0 {
            ms += i64::from(after);
            longest_frame = longest_frame.max(f64::from(after) / 1000.0);
        }
        if key {
            keyframes.push(ms);
        }
        timeline.frame(ms, ms as f64 / 1000.0, key, target);
    }
    timeline.end = ms as f64 / 1000.0;
    // The scan cuts only 1e-3 past the longest, and sums of seconds
    // round off a little either way.
    let longest = target * LONGEST_COPIED + longest_frame + 1e-3 + 1e-9;
    let starts = &timeline.keyframes.as_ref().unwrap().0;
    assert_eq!(starts[0], 0);
    assert_eq!(starts.len(), timeline.len());
    for (segment, &at) in starts.iter().enumerate() {
        let start = timeline.start(segment);
        assert!(
            timeline.duration(segment) <= longest,
            "{segment}: {}",
            timeline.duration(segment)
        );
        if segment == 0 {
            continue;
        }
        let before = timeline.duration(segment - 1);
        if timeline.forced(segment) {
            assert!(
                before > target * LONGEST_COPIED,
                "{segment} cut at {before}"
            );
            assert!(
                keyframes.binary_search(&at).is_err(),
                "{segment} cut at a keyframe"
            );
        } else {
            assert!(before >= target - 1e-3, "{segment} after {before}");
            assert!(
                keyframes.binary_search(&at).is_ok(),
                "{segment} not at a keyframe"
            );
        }
        assert!((start - at as f64 / 1000.0).abs() < 1e-9);
    }
}
