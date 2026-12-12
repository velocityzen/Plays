use std::time::{Duration, Instant};

use super::*;
use crate::media::filtering::SharedFilters;
use crate::media::tests::wait_until;
use crate::testing::fixture;

/// How its frames are made, as a player with no tone mapping or track
/// picked has them.
fn made() -> Made {
    Made {
        pick: 0,
        look: Look::now(),
    }
}

/// Around `time` of `name`'s video, `end` long.
fn around(time: f64, end: f64) -> Around {
    Around {
        time,
        seek: 1,
        stream: 0,
        made: made(),
        start: 0.0,
        end: Some(end),
    }
}

/// Prefetching `name` into a cache of `bound` bytes, open for `made()`.
fn prefetching(name: &str, bound: usize) -> (Prefetch, Arc<FrameCache>) {
    let cache = Arc::new(FrameCache::new(bound));
    cache.open(made());
    let options = DecodeOptions {
        max_short_side: None,
        hardware: false,
        live_recording: 0,
    };
    let looks = (SharedTone::default(), SharedFilters::default());
    let prefetch = Prefetch::spawn(Source::File(fixture(name)), cache.clone(), options, looks);
    (prefetch, cache)
}

/// Wait till it has nothing more to do, and has done something.
#[track_caller]
fn settled(prefetch: &Prefetch, cache: &FrameCache) {
    let mut quiet = None;
    let settled = wait_until(Duration::from_secs(20), || {
        if prefetch.is_busy() || cache.taken() == 0 {
            quiet = None;
            return false;
        }
        let since = quiet.get_or_insert((Instant::now(), cache.taken()));
        if since.1 != cache.taken() {
            *since = (Instant::now(), cache.taken());
        }
        since.0.elapsed() > Duration::from_millis(300)
    });
    assert!(settled, "still prefetching, {} frames kept", cache.len());
}

#[test]
fn it_fills_around_the_playhead_with_the_frames_a_seek_shows() {
    // One keyframe, at the start of 6 seconds.
    let (prefetch, cache) = prefetching("clip-one-key.mp4", usize::MAX);
    prefetch.want(Some(around(3.0, 6.0)));
    settled(&prefetch, &cache);
    // Within 5 seconds of it: all of it.
    assert_eq!(cache.gaps(made(), 0.0, 6.0), []);
    assert_eq!(cache.len(), 150);
    for frame in [0, 1, 74, 75, 76, 149] {
        let time = f64::from(frame) / 25.0 + 0.02;
        let found = cache.find(made(), time, 1).expect("kept").pts;
        assert!(
            (found - f64::from(frame) / 25.0).abs() < 1e-6,
            "{frame} at {found}"
        );
    }
    // None after it.
    assert_eq!(cache.keyframes(), [(0.0, Some(f64::INFINITY))]);
}

#[test]
fn it_decodes_on_one_thread() {
    let (prefetch, cache) = prefetching("clip.mp4", usize::MAX);
    assert_eq!(prefetch.threads(), 0, "none opened till wanted");
    prefetch.want(Some(around(1.0, 2.0)));
    settled(&prefetch, &cache);
    assert_eq!(prefetch.threads(), 1);
}

#[test]
fn the_keyframes_a_skip_lands_on_are_walked_to_outward() {
    // Keyframes at 0 and 1 s.
    let (prefetch, cache) = prefetching("clip.mp4", usize::MAX);
    prefetch.want(Some(around(0.5, 2.0)));
    settled(&prefetch, &cache);
    assert_eq!(
        cache.keyframes(),
        [(0.0, Some(1.0)), (1.0, Some(f64::INFINITY))]
    );
    // Within a second of the keyframe, a skip lands where it's asked to.
    let (to, found) = cache.land(made(), 0.5, true, 1).unwrap();
    assert_eq!((to, found.pts), (0.5, 0.48));
}

#[test]
fn it_gives_way_at_once() {
    let (prefetch, cache) = prefetching("clip-one-key.mp4", usize::MAX);
    prefetch.want(Some(around(3.0, 6.0)));
    assert!(wait_until(Duration::from_secs(20), || prefetch.is_busy()));
    prefetch.want(None);
    // Within a frame's decoding.
    let stopped = wait_until(Duration::from_millis(100), || !prefetch.is_busy());
    assert!(stopped);
    let taken = cache.taken();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(cache.taken(), taken, "it keeps nothing more");
}

#[test]
fn another_playhead_whose_frames_are_kept_decodes_nothing_more() {
    let (prefetch, cache) = prefetching("clip-one-key.mp4", usize::MAX);
    prefetch.want(Some(around(3.0, 6.0)));
    settled(&prefetch, &cache);
    let kept = cache.len();
    // A frame on: nothing more to do there.
    prefetch.want(Some(around(3.04, 6.0)));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(cache.len(), kept);
}

/// How many bytes each of `name`'s frames takes kept.
fn frame_bytes(name: &str) -> usize {
    let (prefetch, cache) = prefetching(name, usize::MAX);
    prefetch.want(Some(around(0.0, 2.0)));
    settled(&prefetch, &cache);
    cache.used() / cache.len()
}

#[test]
fn it_keeps_no_more_than_the_cache_takes() {
    // Three of its frames' worth.
    let frame = frame_bytes("clip.mp4");
    let (prefetch, cache) = prefetching("clip.mp4", 3 * frame);
    prefetch.want(Some(around(1.0, 2.0)));
    settled(&prefetch, &cache);
    assert!(cache.used() <= 3 * frame);
    assert_eq!(cache.len(), 3);
    // The nearest: the playhead's and those just before and after it.
    for time in [0.97, 1.01, 1.05] {
        assert!(cache.has(made(), time), "at {time}");
    }
}

#[test]
fn what_it_couldnt_keep_all_of_is_filled_again_for_a_playhead_moved() {
    // Three of its frames' worth: those nearest 1 s.
    let frame = frame_bytes("clip.mp4");
    let (prefetch, cache) = prefetching("clip.mp4", 3 * frame);
    prefetch.want(Some(around(1.0, 2.0)));
    settled(&prefetch, &cache);
    assert!(!cache.has(made(), 0.29));
    // Stepped back, the same seek's: decoded again from the keyframe at
    // 0, past those further than the ones kept, refused, to the two
    // nearer.
    prefetch.want(Some(around(0.29, 2.0)));
    settled(&prefetch, &cache);
    for time in [0.29, 0.33, 1.01] {
        assert!(cache.has(made(), time), "at {time}");
    }
    assert_eq!(cache.len(), 3);
}

#[test]
fn frames_made_otherwise_than_the_cache_takes_arent_kept() {
    let (prefetch, cache) = prefetching("clip.mp4", usize::MAX);
    let mut other = around(0.5, 2.0);
    other.made.pick = 1;
    prefetch.want(Some(other));
    std::thread::sleep(Duration::from_millis(300));
    assert!(cache.is_empty());
    assert!(!prefetch.is_busy(), "it stopped, refused");
}

#[test]
fn let_go_of_it_stops_and_lets_go_of_the_cache() {
    let (prefetch, cache) = prefetching("clip-one-key.mp4", usize::MAX);
    prefetch.want(Some(around(3.0, 6.0)));
    assert!(wait_until(Duration::from_secs(20), || prefetch.is_busy()));
    drop(prefetch);
    let gone = wait_until(Duration::from_secs(2), || Arc::strong_count(&cache) == 1);
    assert!(gone, "the thread let go of it");
}

#[test]
fn a_plan_fills_the_gap_nearest_within_a_second_then_five_then_walks() {
    let cache = FrameCache::new(usize::MAX);
    cache.open(made());
    let mut plan = Plan {
        around: around(3.0, 10.0),
        reach: f64::INFINITY,
        filled: Vec::new(),
        walk: None,
        forward: true,
    };
    assert_eq!(plan.next(&cache, &[]), Some(Task::Fill(2.0, 4.0)));
    assert_eq!(plan.next(&cache, &[(2.0, 4.0)]), Some(Task::Fill(0.0, 8.0)));
    // Past both windows, where it walks from.
    let tried = [(2.0, 4.0), (0.0, 8.0)];
    assert_eq!(plan.next(&cache, &tried), Some(Task::Start));
    plan.walk = Some([Some(2.5), Some(2.5)]);
    assert_eq!(
        plan.next(&cache, &tried),
        Some(Task::Walk {
            from: 2.5,
            forward: true
        })
    );
    plan.forward = false;
    assert_eq!(
        plan.next(&cache, &tried),
        Some(Task::Walk {
            from: 2.5,
            forward: false
        })
    );
    // One way done, the other.
    plan.walk = Some([Some(7.0), None]);
    assert_eq!(
        plan.next(&cache, &tried),
        Some(Task::Walk {
            from: 7.0,
            forward: true
        })
    );
    plan.walk = Some([None, None]);
    assert_eq!(plan.next(&cache, &tried), None);
    // Walked out of reach, no further.
    plan.walk = Some([Some(40.0), Some(-30.0)]);
    assert_eq!(plan.next(&cache, &tried), None);
    // Filled for this playhead, not again.
    plan.walk = None;
    plan.filled = vec![(2.0, 4.0)];
    assert_eq!(plan.next(&cache, &[]), Some(Task::Fill(0.0, 8.0)));
}

#[test]
fn a_plan_fills_the_nearer_side_first_within_the_media() {
    let cache = FrameCache::new(usize::MAX);
    cache.open(made());
    let keep = |pts: f64, after: Option<f64>| {
        let decoded = crate::media::frame_cache::Decoded {
            pts,
            timestamp: None,
            picture: crate::media::frame_cache::tests::picture(4),
            duration: 0.25,
            after,
        };
        assert!(cache.keep(
            made(),
            decoded,
            Keeper {
                seek: 1,
                around: 3.0,
            }
        ));
    };
    // 2.5 to 3.25 kept: 0.5 before it, 0.75 after it.
    keep(2.5, None);
    keep(2.75, Some(2.5));
    keep(3.0, Some(2.75));
    let mut plan = Plan {
        around: around(3.0, 3.5),
        reach: f64::INFINITY,
        filled: Vec::new(),
        walk: None,
        forward: true,
    };
    // Up to its end, ahead of it nearer.
    assert_eq!(plan.next(&cache, &[]), Some(Task::Fill(3.25, 3.5)));
    assert_eq!(
        plan.next(&cache, &[(3.25, 3.5)]),
        Some(Task::Fill(2.0, 2.5))
    );
    // Nearer than the cache refused a frame, alone.
    plan.reach = 0.4;
    assert_eq!(plan.next(&cache, &[(3.25, 3.5)]), Some(Task::Start));
    plan.reach = 0.2;
    assert_eq!(plan.next(&cache, &[]), Some(Task::Start));
    plan.reach = f64::INFINITY;
    // Not before its start.
    let plan = Plan {
        around: around(0.5, 3.5),
        ..plan
    };
    assert_eq!(plan.next(&cache, &[]), Some(Task::Fill(0.0, 1.5)));
}
