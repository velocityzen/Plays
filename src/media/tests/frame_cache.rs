use std::sync::Arc;

use gpui::RenderImage;

use super::*;
use crate::media::picture::Look;

/// A frame's duration, as its decoder has it.
const FRAME: f64 = 0.0625;

pub(crate) fn made(pick: u64) -> Made {
    Made {
        pick,
        look: Look {
            gamma: [1.0, 1.0],
            tone: ::hdr::ToneMapping::default(),
        },
    }
}

/// A picture of `bytes` bytes, a multiple of 4.
pub(crate) fn picture(bytes: usize) -> Picture {
    let pixels = image::RgbaImage::new((bytes / 4) as u32, 1);
    Picture::Image(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

/// The frame at `pts`, `bytes` big, decoded on from the one at `after`.
pub(crate) fn decoded(pts: f64, after: Option<f64>, bytes: usize) -> Decoded {
    Decoded {
        pts,
        timestamp: Some((pts * 1000.0) as i64),
        picture: picture(bytes),
        duration: FRAME,
        after,
    }
}

/// For the playhead at `around` after seek `seek`.
fn at(seek: u64, around: f64) -> Keeper {
    Keeper { seek, around }
}

/// A cache of `frames` frames' worth of 400 bytes, open for `made(0)`.
fn opened(frames: usize) -> FrameCache {
    let cache = FrameCache::new(frames * 400);
    cache.open(made(0));
    cache
}

/// Keep the frames at `times`, each decoded on from the one before, the
/// first after a seek there.
fn run(cache: &FrameCache, times: &[f64]) {
    let mut after = None;
    for &pts in times {
        assert!(cache.keep(made(0), decoded(pts, after, 400), at(1, times[0])));
        after = Some(pts);
    }
}

fn found(cache: &FrameCache, time: f64) -> Option<f64> {
    cache.find(made(0), time, 1).map(|found| found.pts)
}

#[test]
fn a_seek_finds_the_frame_an_exact_seek_shows() {
    let cache = opened(8);
    run(&cache, &[1.0, 1.0625, 1.125]);
    assert_eq!(found(&cache, 1.0), Some(1.0));
    assert_eq!(found(&cache, 1.06), Some(1.0));
    assert_eq!(found(&cache, 1.0625), Some(1.0625));
    assert_eq!(found(&cache, 1.18), Some(1.125));
    // Past the last, nothing's known of what shows.
    assert_eq!(found(&cache, 1.1875), None);
    // Before the first after a seek, a seek lands on another keyframe.
    assert_eq!(found(&cache, 0.999), None);
    let kept = cache.find(made(0), 1.07, 1).unwrap();
    assert_eq!(kept.timestamp, Some(1062));
}

#[test]
fn a_frame_decoded_on_to_shows_from_when_the_one_before_it_stops() {
    let cache = opened(8);
    // The one before it, unkept, decoded on to it from far before: a gap
    // between them, as times are rounded.
    assert!(cache.keep(made(0), decoded(1.0, Some(0.875), 400), at(1, 0.0)));
    assert_eq!(found(&cache, 0.9375), Some(1.0));
    assert_eq!(found(&cache, 0.937), None);
    assert_eq!(found(&cache, 1.06), Some(1.0));
    // Decoded again after a seek to it, nothing decoded before it: it
    // still does.
    assert!(cache.keep(made(0), decoded(1.0, None, 400), at(2, 1.0)));
    assert_eq!(found(&cache, 0.9375), Some(1.0));
}

#[test]
fn nothing_is_kept_till_it_opens_nor_once_it_closes() {
    let cache = FrameCache::new(4000);
    assert!(!cache.keep(made(0), decoded(0.0, None, 400), at(1, 0.0)));
    assert!(cache.is_empty());
    cache.open(made(0));
    run(&cache, &[0.0, 0.0625]);
    assert_eq!(cache.used(), 800);
    cache.close();
    assert_eq!((cache.len(), cache.used()), (0, 0));
    assert_eq!(found(&cache, 0.0), None);
    assert!(!cache.keep(made(0), decoded(0.0, None, 400), at(1, 0.0)));
    assert_eq!(cache.taken(), 2);
}

#[test]
fn a_frame_made_otherwise_is_neither_kept_nor_found() {
    let cache = opened(8);
    run(&cache, &[0.0, 0.0625]);
    assert!(cache.find(made(1), 0.0, 1).is_none(), "of another track");
    assert!(!cache.keep(made(1), decoded(0.125, Some(0.0625), 400), at(1, 0.0)));
    let mut brighter = made(0);
    brighter.look.gamma = [1.2, 1.0];
    assert!(
        cache.find(brighter, 0.0, 1).is_none(),
        "converted otherwise"
    );

    // Made otherwise from now on: what it kept goes.
    cache.open(made(1));
    assert!(cache.is_empty());
    assert!(cache.find(made(0), 0.0, 1).is_none());
    assert_eq!(cache.gaps(made(0), 0.0, 1.0), [(0.0, 1.0)]);
    // Opened the same again, it keeps them.
    assert!(cache.keep(made(1), decoded(0.0, None, 400), at(1, 0.0)));
    cache.open(made(1));
    assert_eq!(cache.len(), 1);
}

#[test]
fn it_keeps_no_more_than_its_bound_those_of_earlier_seeks_let_go_of_first() {
    let cache = opened(3);
    run(&cache, &[0.0, 0.0625, 0.125]);
    assert_eq!(cache.used(), 1200);
    let keep = |pts: f64, after, keeper| cache.keep(made(0), decoded(pts, after, 400), keeper);
    let has = |time| cache.has(made(0), time);
    // Shown by a later seek: wanted over those of the one before.
    assert!(cache.find(made(0), 0.125, 2).is_some());
    // A later seek's frame pushes out the earlier seek's furthest from
    // where it went, then the next, then the later seek's.
    assert!(keep(1.0, None, at(3, 1.0)));
    assert_eq!(cache.used(), 1200);
    assert!(has(0.0) && !has(0.0625) && has(0.125) && has(1.0));
    assert!(keep(1.0625, Some(1.0), at(3, 1.0)));
    assert!(!has(0.0) && has(0.125));
    assert!(keep(1.125, Some(1.0625), at(3, 1.0)));
    assert!(!has(0.125));
    assert_eq!(cache.used(), 1200);

    // Of one seek's, one further from where it went can't push out those
    // nearer; one nearer pushes out the furthest.
    assert!(!keep(1.1875, Some(1.125), at(3, 1.0)));
    assert!(keep(0.9375, Some(0.875), at(3, 1.0)));
    assert!(has(0.9375) && has(1.0) && has(1.0625) && !has(1.125));
    // An earlier seek's pushes out nothing of a later one's.
    assert!(!keep(5.0, None, at(2, 5.0)));
    // A frame found again is wanted as the playhead of its seek.
    assert!(cache.find(made(0), 1.07, 4).is_some());
    assert!(keep(2.0, None, at(4, 2.0)));
    assert!(has(1.0625) && has(2.0));
}

#[test]
fn a_frame_bigger_than_its_bound_is_not_kept() {
    let cache = opened(2);
    run(&cache, &[0.0]);
    assert!(!cache.keep(made(0), decoded(0.0625, Some(0.0), 1200), at(1, 0.0)));
    assert_eq!((cache.len(), cache.used()), (1, 400));
}

#[test]
fn a_frame_kept_again_is_kept_once() {
    let cache = opened(4);
    run(&cache, &[0.0, 0.0625]);
    // Decoded again, after a seek to it: what's known of it stays.
    assert!(cache.keep(made(0), decoded(0.0625, None, 400), at(1, 0.0)));
    assert_eq!((cache.len(), cache.used()), (2, 800));
    assert_eq!(found(&cache, 0.0625), Some(0.0625));
    assert_eq!(cache.gaps(made(0), 0.0, 0.125), []);
}

#[test]
fn gaps_are_the_times_no_frame_kept_shows_at() {
    let cache = opened(16);
    assert_eq!(cache.gaps(made(0), 0.0, 1.0), [(0.0, 1.0)]);
    run(&cache, &[0.25, 0.3125, 0.375]);
    run(&cache, &[0.625]);
    assert!(cache.keep(made(0), decoded(0.6875, Some(0.625), 400), at(1, 0.0)));
    assert_eq!(
        cache.gaps(made(0), 0.0, 1.0),
        [(0.0, 0.25), (0.4375, 0.625), (0.75, 1.0)]
    );
    assert_eq!(cache.gaps(made(0), 0.25, 0.4), []);
    assert_eq!(cache.gaps(made(0), 0.4, 0.65), [(0.4375, 0.625)]);
    assert_eq!(cache.gaps(made(0), 0.5, 0.5), []);
    assert_eq!(cache.gaps(made(1), 0.25, 0.375), [(0.25, 0.375)]);
}

#[test]
fn a_skip_lands_as_the_demuxer_lands_it() {
    let cache = opened(32);
    cache.keyframe(made(0), 0.0, Some(4.0));
    cache.keyframe(made(0), 4.0, Some(8.0));
    run(&cache, &[0.0, 0.0625]);
    run(&cache, &[2.5, 2.5625]);
    run(&cache, &[4.0]);
    run(&cache, &[0.5, 0.5625]);
    let land = |time, forward| {
        let (to, found) = cache.land(made(0), time, forward, 1)?;
        Some((to, found.pts))
    };
    // Far from the keyframe before it: on it going back, on the next
    // going forward.
    assert_eq!(land(2.5, false), Some((0.0, 0.0)));
    assert_eq!(land(2.5, true), Some((4.0, 4.0)));
    // Near it, exactly.
    assert_eq!(land(0.53, true), Some((0.53, 0.5)));
    assert_eq!(land(4.0, false), Some((4.0, 4.0)));
    // Past the keyframes whose next is known, or onto a frame not kept,
    // it isn't known.
    assert_eq!(land(9.0, false), None);
    assert_eq!(land(4.5, true), None);
    assert_eq!(land(1.0, true), None, "exactly at 1, not kept");
    assert_eq!(
        cache.keyframes(),
        [(0.0, Some(4.0)), (4.0, Some(8.0)), (8.0, None)]
    );
    assert!(cache.land(made(1), 2.5, false, 1).is_none());

    // None after the last: forward, onto the time asked for.
    cache.keyframe(made(0), 8.0, Some(f64::INFINITY));
    run(&cache, &[9.5]);
    assert_eq!(land(9.53, true), Some((9.53, 9.5)));
    assert_eq!(land(9.53, false), None, "onto 8, not kept");
    assert_eq!(
        cache.keyframes(),
        [
            (0.0, Some(4.0)),
            (4.0, Some(8.0)),
            (8.0, Some(f64::INFINITY))
        ]
    );
}

#[test]
fn a_skip_before_any_keyframe_known_isnt_landed() {
    let cache = opened(8);
    cache.keyframe(made(0), 2.0, None);
    run(&cache, &[1.0]);
    assert!(cache.land(made(0), 1.0, false, 1).is_none());
    assert!(
        cache.land(made(0), 2.5, true, 1).is_none(),
        "the next unknown"
    );
}

/// A cache going, the last hold on it let go of, is a change: a test
/// waiting for it to go looks again then.
#[test]
fn a_cache_going_is_a_change() {
    let cache = Arc::new(opened(8));
    let gone = Arc::downgrade(&cache);
    let seen = crate::testing::changes();
    drop(cache);
    assert!(crate::testing::changes() > seen, "no change said");
    assert_eq!(gone.strong_count(), 0);
}

/// A hold let go of while another is kept leaves the cache, which a test
/// waiting for it to go waits on.
#[test]
fn a_cache_still_held_elsewhere_stays() {
    let cache = Arc::new(opened(8));
    let gone = Arc::downgrade(&cache);
    let kept = cache.clone();
    drop(cache);
    assert_eq!(gone.strong_count(), 1, "kept");
    drop(kept);
    assert_eq!(gone.strong_count(), 0);
}
