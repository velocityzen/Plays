use std::sync::Arc;

use gpui::RenderImage;

use super::hooks::join;
use super::*;
use crate::picture::Look;

/// A frame's duration, as its decoder has it.
const FRAME: f64 = 0.0625;

pub fn made(pick: u64) -> Made {
    Made {
        pick,
        look: Look {
            gamma: [1.0, 1.0],
            tone: ::hdr::ToneMapping::default(),
            colors: None,
        },
    }
}

/// A picture of `bytes` bytes, a multiple of 4.
pub fn picture(bytes: usize) -> Picture {
    let pixels = image::RgbaImage::new((bytes / 4) as u32, 1);
    Picture::Image(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

/// The frame at `pts`, `bytes` big, decoded on from the one at `after`.
pub fn decoded(pts: f64, after: Option<f64>, bytes: usize) -> Decoded {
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
    Keeper {
        taker: 0,
        seek,
        around,
        playing: false,
    }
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

/// Files of their own, shared as `sharing` says.
fn files(sharing: Sharing) -> Files {
    Files::new(sharing)
}

/// For `taker`'s playhead at `around` after its seek `seek`.
fn of(taker: u64, seek: u64, around: f64) -> Keeper {
    Keeper {
        taker,
        seek,
        around,
        playing: false,
    }
}

#[test]
fn players_of_one_file_share_its_cache_its_bound_growing_with_them() {
    let mut files = files(Sharing::SHARED);
    let one = files.joined(Some("a".into()));
    let two = files.joined(Some("a".into()));
    let other = files.joined(Some("b".into()));
    assert!(Arc::ptr_eq(&one.cache, &two.cache));
    assert!(!Arc::ptr_eq(&one.cache, &other.cache), "another file's");
    assert_ne!(one.taker, two.taker);
    assert_eq!(one.cache.usage().1, 2 * CACHE_BYTES);
    assert_eq!(other.cache.usage().1, CACHE_BYTES);
    assert!(!files.needs_balance());
    drop(two);
    assert!(files.needs_balance(), "one left");
    drop(files.balance());
    assert_eq!(one.cache.usage().1, CACHE_BYTES, "shrunk back");
    drop((one, other));
    assert_eq!(files.len(), 0, "let go of with its last player");
    let again = files.joined(Some("a".into()));
    assert_eq!(again.cache.usage(), (0, CACHE_BYTES), "afresh");
}

#[test]
fn the_apps_players_of_one_file_share_its_cache_and_of_another_or_a_stream_dont() {
    let one = join(Some("a".into()));
    let two = join(Some("a".into()));
    assert!(Arc::ptr_eq(&one.cache, &two.cache));
    assert_eq!(one.cache.usage().1, 2 * CACHE_BYTES, "the whole bound each");
    let other = join(Some("b".into()));
    assert!(!Arc::ptr_eq(&one.cache, &other.cache), "another file's");
    let (a, b) = (join(None), join(None));
    assert!(!Arc::ptr_eq(&a.cache, &b.cache), "a stream's");
}

#[test]
fn apart_or_for_a_stream_each_player_has_a_cache_of_its_own() {
    let mut shared = files(Sharing::SHARED);
    let (a, b) = (shared.joined(None), shared.joined(None));
    assert!(!Arc::ptr_eq(&a.cache, &b.cache), "a stream's");
    let mut apart = files(Sharing::APART);
    let (a, b) = (
        apart.joined(Some("a".into())),
        apart.joined(Some("a".into())),
    );
    assert!(!Arc::ptr_eq(&a.cache, &b.cache));
    assert_eq!(apart.len(), 0);
}

/// Without a test's hooks, files keep within what the machine has room for,
/// and locking a cache or reading a file's key counts, holds and waits for
/// nothing.
#[test]
fn without_a_tests_hooks_files_have_the_machines_budget_and_nothing_is_counted_or_held() {
    assert_eq!(size_of::<Unhooked>(), 0);
    assert_eq!(<Unhooked as Hooks>::budget(), budget_of(machine_memory()));
    let locks = hooks::locks_here();
    <Unhooked as Hooks>::locking();
    assert_eq!(hooks::locks_here(), locks, "not counted");

    // Held by another thread, read here it would wait for the gate.
    let path = std::env::temp_dir().join("unhooked-key.mkv");
    let held = std::thread::spawn({
        let path = path.clone();
        move || hooks::hold(&path)
    })
    .join()
    .unwrap();
    <Unhooked as Hooks>::reading_key(&path);
    assert_eq!(held.gate.reached(), 0, "never came to the gate");
    assert!(!held.read_where_held());
}

/// In a test, the players of each thread join files of their own, with
/// the test's budget, so tests running at once don't share a cache.
#[test]
fn a_tests_players_join_its_threads_own_files() {
    let here = join(Some("a".into()));
    let there = std::thread::spawn(|| join(Some("a".into())).cache.clone())
        .join()
        .unwrap();
    assert!(!Arc::ptr_eq(&here.cache, &there), "another thread's");
    let budget = hooks::with_files(|files| files.budget);
    assert_eq!(budget, hooks::TEST_BUDGET);
}

#[test]
fn each_player_after_the_first_adds_as_its_growth_says() {
    assert_eq!(Growth::EACH.bound(3), 3 * CACHE_BYTES);
    assert_eq!(Growth::HALF.bound(3), 2 * CACHE_BYTES);
    assert_eq!(Growth::FIXED.bound(3), CACHE_BYTES);
    assert_eq!(Growth::EACH.bound(0), CACHE_BYTES, "never less than one's");
}

#[test]
fn closed_it_lets_go_of_every_takers_frames_till_one_opens_it() {
    let cache = FrameCache::new(8 * 400);
    cache.open_for(1, made(0));
    cache.open_for(2, made(0));
    assert!(cache.keep(made(0), decoded(1.0, None, 400), of(1, 1, 1.0)));
    cache.close();
    assert!(cache.is_empty() && !cache.takes());
    assert!(!cache.keep(made(0), decoded(1.0, None, 400), of(2, 1, 1.0)));
    cache.open_for(2, made(0));
    assert!(cache.keep(made(0), decoded(1.0, None, 400), of(2, 1, 1.0)));
}

#[test]
fn takers_find_each_others_frames_kept_while_any_takes_them() {
    let cache = FrameCache::new(8 * 400);
    cache.open_for(1, made(0));
    cache.open_for(2, made(0));
    assert!(cache.keep(made(0), decoded(1.0, None, 400), of(1, 1, 1.0)));
    let found = cache.find_for(2, made(0), 1.01, 1);
    assert_eq!(found.map(|found| found.pts), Some(1.0), "the other's");
    cache.close_for(1);
    assert!(cache.has(made(0), 1.01), "taken still");
    cache.close_for(2);
    assert!(cache.is_empty(), "taken by none");
}

#[test]
fn past_its_bound_a_takers_frames_of_its_earlier_seeks_go_before_anothers() {
    let cache = FrameCache::new(4 * 400);
    cache.open_for(1, made(0));
    cache.open_for(2, made(0));
    for (taker, around) in [(1, 1.0), (2, 5.0)] {
        assert!(cache.keep(made(0), decoded(around, None, 400), of(taker, 1, around)));
        let next = around + FRAME;
        assert!(cache.keep(
            made(0),
            decoded(next, Some(around), 400),
            of(taker, 1, around)
        ));
    }
    // Taker 2 seeks on: room made of its own frames, the further first.
    assert!(cache.keep(made(0), decoded(9.0, None, 400), of(2, 2, 9.0)));
    assert!(cache.has(made(0), 1.0) && cache.has(made(0), 1.0 + FRAME));
    assert!(cache.has(made(0), 5.0) && !cache.has(made(0), 5.0 + FRAME));
    // Gone, taker 1's go first.
    cache.close_for(1);
    assert!(cache.keep(made(0), decoded(9.0 + FRAME, Some(9.0), 400), of(2, 2, 9.0)));
    assert_eq!(cache.len(), 4);
    assert!(cache.has(made(0), 5.0), "taker 2's earlier seek's");
    assert!(!cache.has(made(0), 1.0) || !cache.has(made(0), 1.0 + FRAME));
}

#[test]
fn a_preview_peeks_at_a_frame_of_its_pick_however_its_made() {
    let cache = FrameCache::new(8 * 400);
    let other = Made {
        look: Look {
            gamma: [2.2, 2.2],
            ..made(0).look
        },
        ..made(0)
    };
    cache.open_for(1, other);
    assert!(cache.keep(other, decoded(1.0, None, 400), of(1, 1, 1.0)));
    let (found, till) = cache.peek(0, None, 1.01).unwrap();
    assert_eq!((found.pts, till), (1.0, 1.0 + FRAME));
    assert!(cache.peek(1, None, 1.01).is_none(), "another pick");
    assert!(cache.peek(0, None, 3.0).is_none(), "none kept there");
    let hlg = Some(ColorFormat::Hlg);
    assert!(cache.peek(0, hlg, 1.01).is_none(), "read otherwise");
    // Those kept as they were read before go as it's read otherwise.
    let read_as = Made {
        look: Look {
            colors: hlg,
            ..other.look
        },
        ..other
    };
    cache.open_for(1, read_as);
    assert!(cache.keep(read_as, decoded(1.0, None, 400), of(1, 1, 1.0)));
    assert!(cache.peek(0, hlg, 1.01).is_some());
    assert!(cache.peek(0, None, 1.01).is_none(), "read as labeled");
}

/// For `taker` playing, its playhead at `around` after its seek `seek`.
fn playing(taker: u64, seek: u64, around: f64) -> Keeper {
    Keeper {
        taker,
        seek,
        around,
        playing: true,
    }
}

/// What a follower finds, told apart.
#[derive(Debug, PartialEq)]
enum Seen {
    Frame(f64),
    Coming,
    Not,
}

/// What taker 2, playing at 1×, finds after the frame at `after`, its
/// playhead at `after`, `following` another already or not.
fn follows(cache: &FrameCache, after: f64, following: bool) -> Seen {
    follows_as(cache, 2, after, following)
}

/// As `follows`, for `taker`.
fn follows_as(cache: &FrameCache, taker: u64, after: f64, following: bool) -> Seen {
    let follower = Follow {
        taker,
        made: made(0),
        seek: 1,
        now: after,
        rate: 1.0,
        after,
        following,
    };
    match cache.follow(follower, after + FRAME) {
        Followed::Frame(found) => Seen::Frame(found.pts),
        Followed::Coming => Seen::Coming,
        Followed::NoneToFollow => Seen::Not,
    }
}

/// Taker 1 keeping as it plays, its playhead a second on from `at`, in
/// front of taker 2 at `at`.
fn leading(at: f64) -> Keeper {
    playing(1, 1, at + 1.0)
}

/// A cache with takers 1 and 2 playing at 1× from `times[0]`, taker 1
/// having kept the frames at `times`, each decoded on from the one
/// before, `leading`.
fn led(times: &[f64]) -> FrameCache {
    led_in(64 * 400, times)
}

/// As `led`, keeping no more than `bound` bytes.
fn led_in(bound: usize, times: &[f64]) -> FrameCache {
    let cache = FrameCache::new(bound);
    for taker in [1, 2] {
        cache.open_for(taker, made(0));
        cache.play_for(taker, Some(1.0), times[0]);
    }
    let mut after = None;
    for &pts in times {
        let frame = decoded(pts, after, 400);
        assert!(cache.keep(made(0), frame, leading(times[0])));
        after = Some(pts);
    }
    cache
}

/// Four frames, from 1.0 on.
const FOUR: [f64; 4] = [1.0, 1.0 + FRAME, 1.0 + 2.0 * FRAME, 1.0 + 3.0 * FRAME];

#[test]
fn a_follower_finds_the_frame_after_its_last_that_another_playing_kept_then_waits_for_the_next() {
    let cache = led(&FOUR);
    assert_eq!(follows(&cache, FOUR[0], false), Seen::Frame(FOUR[1]));
    assert_eq!(follows(&cache, FOUR[1], true), Seen::Frame(FOUR[2]));
    // Level with the one it follows, that one decodes the next yet.
    assert_eq!(follows(&cache, FOUR[3], true), Seen::Coming);
    assert_eq!(
        follows(&cache, FOUR[3], false),
        Seen::Not,
        "nothing to start on"
    );
}

#[test]
fn none_leads_a_follower_but_another_playing_at_its_speed() {
    let paused = led(&FOUR);
    paused.play_for(1, None, FOUR[0]);
    assert_eq!(
        follows(&paused, FOUR[0], false),
        Seen::Not,
        "it starts on none"
    );
    // Following, with none in front, it decodes its own at once, the
    // frames kept or not.
    assert_eq!(follows(&paused, FOUR[0], true), Seen::Not);
    assert_eq!(follows(&paused, FOUR[3], true), Seen::Not, "nor waits");

    let faster = led(&FOUR);
    faster.play_for(1, Some(2.0), FOUR[0]);
    assert_eq!(follows(&faster, FOUR[0], false), Seen::Not);
    assert_eq!(follows(&faster, FOUR[3], true), Seen::Not);

    let gone = led(&FOUR);
    gone.close_for(1);
    assert_eq!(follows(&gone, FOUR[0], false), Seen::Not);
    assert_eq!(follows(&gone, FOUR[3], true), Seen::Not);
}

#[test]
fn once_the_one_decoding_pauses_the_follower_in_front_decodes_its_own_and_those_behind_go_on() {
    let times: Vec<f64> = (0..8).map(|k| 1.0 + f64::from(k) * FRAME).collect();
    let cache = led_in(256 * 400, &times);
    for taker in [3, 4] {
        cache.open_for(taker, made(0));
        cache.play_for(taker, Some(1.0), times[0]);
    }
    assert_eq!(follows(&cache, times[0], false), Seen::Frame(times[1]));
    assert_eq!(
        follows_as(&cache, 3, times[4], false),
        Seen::Frame(times[5])
    );
    cache.play_for(1, None, times[0]);
    assert_eq!(follows_as(&cache, 3, times[5], true), Seen::Not, "in front");
    assert_eq!(follows(&cache, times[1], true), Seen::Frame(times[2]));
    // Following, taker 3 leads none.
    assert_eq!(follows_as(&cache, 4, times[0], false), Seen::Not);
    // Decoding its own again, it does, once it keeps one.
    cache.follow_for(3, None);
    let frame = decoded(times[7] + FRAME, Some(times[7]), 400);
    assert!(cache.keep(made(0), frame, playing(3, 1, times[5])));
    assert_eq!(
        follows_as(&cache, 4, times[0], false),
        Seen::Frame(times[1])
    );
}

#[test]
fn within_two_frames_of_another_the_taker_opened_later_is_in_front() {
    let cache = led(&FOUR);
    cache.open_for(3, made(0));
    cache.play_for(3, Some(1.0), FOUR[0]);
    cache.play_for(1, None, FOUR[0]);
    // Taker 2 follows on behind 3, a frame on.
    assert_eq!(follows_as(&cache, 3, FOUR[1], false), Seen::Not);
    cache.follow_for(
        3,
        Some(Arc::downgrade(&Arc::new(Rings::default())) as Weak<Rings>),
    );
    assert_eq!(follows(&cache, FOUR[0], true), Seen::Frame(FOUR[1]));
    assert_eq!(follows_as(&cache, 3, FOUR[1], true), Seen::Not);
    // Three frames on, taker 2 is.
    assert_eq!(follows_as(&cache, 3, FOUR[0], true), Seen::Not);
    assert_eq!(follows(&cache, FOUR[3], true), Seen::Not);
}

#[test]
fn a_follower_starts_within_half_its_reach_of_the_one_ahead_and_goes_on_within_all_of_it() {
    // Two takers' halves of the bound: 16 frames reached ahead of each.
    let times: Vec<f64> = (0..12).map(|k| 1.0 + f64::from(k) * FRAME).collect();
    let cache = led(&times);
    assert_eq!(cache.len(), 12);
    // Ten frames on to the one ahead's last.
    assert_eq!(follows(&cache, times[0], false), Seen::Not, "starting");
    assert_eq!(follows(&cache, times[0], true), Seen::Frame(times[1]));
    let near = led(&times[..9]);
    assert_eq!(follows(&near, times[0], false), Seen::Frame(times[1]));
}

#[test]
fn a_follower_not_taking_frames_as_they_are_made_finds_none() {
    let closed = led(&FOUR);
    closed.close_for(2);
    assert_eq!(follows(&closed, FOUR[0], true), Seen::Not);
    let filtered = led(&FOUR);
    filtered.open_for(2, made(1));
    assert_eq!(follows(&filtered, FOUR[0], true), Seen::Not);
}

#[test]
fn a_follower_starts_only_on_frames_kept_through_to_those_of_the_one_ahead() {
    // The third frame left out.
    let cache = led(&FOUR[..2]);
    let frame = decoded(FOUR[3], Some(FOUR[2]), 400);
    assert!(cache.keep(made(0), frame, leading(FOUR[0])));
    assert_eq!(follows(&cache, FOUR[0], false), Seen::Not);
    // Once kept through, it does.
    let frame = decoded(FOUR[2], Some(FOUR[1]), 400);
    assert!(cache.keep(made(0), frame, leading(FOUR[0])));
    assert_eq!(follows(&cache, FOUR[0], false), Seen::Frame(FOUR[1]));
}

#[test]
fn frames_kept_playing_further_ahead_of_a_playhead_than_it_reaches_go() {
    // Two takers' halves of the bound: four frames reached ahead of each.
    let cache = FrameCache::new(16 * 400);
    for taker in [1, 2] {
        cache.open_for(taker, made(0));
        cache.play_for(taker, Some(1.0), 1.0);
    }
    let mut after = None;
    for k in 0..6 {
        let pts = 1.0 + f64::from(k) * FRAME;
        assert!(cache.keep(made(0), decoded(pts, after, 400), playing(1, 1, 1.0)));
        after = Some(pts);
    }
    // Let go of as the next is kept.
    assert_eq!(cache.len(), 5);
    assert!(!cache.has(made(0), 1.0 + 4.0 * FRAME), "past its reach");
    assert!(cache.has(made(0), 1.0 + 3.0 * FRAME));
}

#[test]
fn a_follower_waits_for_no_frame_the_one_ahead_decoded_but_did_not_keep() {
    // The second frame left out.
    let cache = led(&[FOUR[0]]);
    let frame = decoded(FOUR[2], Some(FOUR[1]), 400);
    assert!(cache.keep(made(0), frame, leading(FOUR[0])));
    assert_eq!(follows(&cache, FOUR[0], true), Seen::Not);
}

#[test]
fn frames_kept_playing_go_once_shown_before_every_playhead_playing_room_or_not() {
    let cache = FrameCache::new(64 * 400);
    cache.open_for(1, made(0));
    for (pts, after) in [(5.0, None), (5.0 + FRAME, Some(5.0))] {
        assert!(cache.keep(made(0), decoded(pts, after, 400), of(1, 1, 5.0)));
    }
    cache.open_for(2, made(0));
    cache.play_for(2, Some(1.0), FOUR[0]);
    let mut after = None;
    for (k, &pts) in FOUR.iter().enumerate() {
        // Its playhead a frame behind the frame it decodes.
        let around = FOUR[k.saturating_sub(1)];
        let frame = decoded(pts, after, 400);
        assert!(cache.keep(made(0), frame, playing(2, 1, around)), "{pts}");
        after = Some(pts);
    }
    assert!(
        cache.has(made(0), 5.0) && cache.has(made(0), 5.0 + FRAME),
        "paused"
    );
    assert!(!cache.has(made(0), FOUR[0]) && !cache.has(made(0), FOUR[1]));
    assert!(cache.has(made(0), FOUR[2]) && cache.has(made(0), FOUR[3]));
    assert_eq!(cache.len(), 4);
    // Behind another playing, they stay for it.
    cache.open_for(3, made(0));
    cache.play_for(3, Some(1.0), FOUR[2]);
    cache.play_for(2, Some(1.0), FOUR[3]);
    let frame = decoded(FOUR[3] + FRAME, Some(FOUR[3]), 400);
    assert!(cache.keep(made(0), frame, playing(2, 1, FOUR[3])));
    assert!(cache.has(made(0), FOUR[2]), "ahead of taker 3");
}

#[test]
fn past_its_bound_the_frames_ahead_of_a_playhead_playing_stay_before_those_far_from_a_paused_one() {
    // Two frames of 400 bytes reached ahead of a playhead.
    let cache = FrameCache::new(10 * 400);
    cache.open_for(1, made(0));
    for pts in [5.0, 7.0] {
        assert!(cache.keep(made(0), decoded(pts, None, 1600), of(1, 1, 5.0)));
    }
    cache.open_for(2, made(0));
    cache.play_for(2, Some(1.0), FOUR[0]);
    let mut after = None;
    for &pts in &FOUR[1..] {
        let frame = decoded(pts, after, 400);
        assert!(cache.keep(made(0), frame, playing(2, 1, FOUR[0])), "{pts}");
        after = Some(pts);
    }
    assert!(cache.has(made(0), 5.0), "at the paused playhead");
    assert!(!cache.has(made(0), 7.0), "far from it");
    assert!(FOUR[1..].iter().all(|&pts| cache.has(made(0), pts)));
}

/// Counts its rings.
#[derive(Default)]
struct Rings(std::sync::atomic::AtomicUsize);

impl Bell for Rings {
    fn ring(&self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
}

impl Rings {
    fn rang(&self) -> usize {
        self.0.swap(0, std::sync::atomic::Ordering::Relaxed)
    }
}

#[test]
fn a_follower_is_rung_as_another_playing_keeps_a_frame_plays_or_not_or_goes() {
    let cache = led(&[FOUR[0]]);
    let rings = Arc::new(Rings::default());
    let bell: Weak<dyn Bell> = Arc::downgrade(&rings) as Weak<Rings>;
    cache.follow_for(2, Some(bell));
    assert!(cache.keep(
        made(0),
        decoded(FOUR[1], Some(FOUR[0]), 400),
        leading(FOUR[0])
    ));
    assert_eq!(rings.rang(), 1, "kept");
    cache.play_for(1, None, FOUR[0]);
    assert_eq!(rings.rang(), 1, "paused");
    assert!(cache.keep(
        made(0),
        decoded(FOUR[2], Some(FOUR[1]), 400),
        of(1, 1, FOUR[0])
    ));
    assert_eq!(rings.rang(), 0, "kept paused");
    assert!(cache.keep(
        made(0),
        decoded(FOUR[3], Some(FOUR[2]), 400),
        playing(2, 1, FOUR[0])
    ));
    assert_eq!(rings.rang(), 0, "its own");
    cache.close_for(1);
    assert_eq!(rings.rang(), 1, "gone");

    // No longer following, or gone, none rings.
    cache.open_for(1, made(0));
    cache.follow_for(2, None);
    cache.play_for(1, Some(1.0), FOUR[0]);
    assert_eq!(rings.rang(), 0);
    let bell: Weak<dyn Bell> = Arc::downgrade(&rings) as Weak<Rings>;
    cache.follow_for(2, Some(bell));
    drop(rings);
    cache.play_for(1, None, FOUR[0]);
}

/// A cache going, the last hold on it let go of, is a change: a test
/// waiting for it to go looks again then.
#[test]
fn a_cache_going_is_a_change() {
    let cache = Arc::new(opened(8));
    let gone = Arc::downgrade(&cache);
    let seen = crate::testing::changes_here();
    drop(cache);
    assert!(crate::testing::changes_here() > seen, "no change said");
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

#[test]
fn cleared_it_keeps_no_frame_but_its_takers_take_on_and_the_keyframes_stay() {
    let cache = opened(8);
    cache.keyframe(made(0), 0.0, Some(4.0));
    run(&cache, &[1.0, 1.0 + FRAME, 1.0 + 2.0 * FRAME]);
    let keyframes = cache.keyframes();
    cache.clear();
    assert!(cache.is_empty(), "{} kept", cache.len());
    assert_eq!(cache.used(), 0);
    assert_eq!(found(&cache, 1.0), None);
    assert!(cache.takes());
    assert_eq!(cache.keyframes(), keyframes);
    run(&cache, &[2.0]);
    assert_eq!(found(&cache, 2.0), Some(2.0));
}

#[test]
fn a_cache_cleared_open_for_none_and_holding_nothing_stays_so() {
    let cache = FrameCache::new(8 * 400);
    cache.clear();
    assert!(!cache.takes());
    assert!(cache.is_empty());
    assert!(!cache.keep(made(0), decoded(1.0, None, 400), at(1, 1.0)));
}

#[test]
fn cleared_under_a_follower_it_rings_it_to_find_its_frames_gone() {
    let cache = led(&FOUR);
    let rings = Arc::new(Rings::default());
    let bell: Weak<dyn Bell> = Arc::downgrade(&rings) as Weak<Rings>;
    cache.follow_for(2, Some(bell));
    assert_eq!(follows(&cache, FOUR[0], false), Seen::Frame(FOUR[1]));
    rings.rang();
    cache.clear();
    assert_eq!(rings.rang(), 1);
    assert_eq!(follows(&cache, FOUR[1], true), Seen::Not);
}

/// A player that joins the cache another of its file made has its frames and
/// the keyframes it knows moved there, wanted as they were. The cache it had
/// takes none after that.
#[test]
fn the_frames_a_player_kept_before_it_joined_its_file_move_into_its_cache() {
    let mut files = files(Sharing::SHARED);
    let first = files.joined(Some("a".into()));
    first.cache.open_for(first.taker, made(0));
    let mut second = Joined::alone();
    second.cache.open_for(second.taker, made(0));
    let kept_at = of(second.taker, 3, 1.0);
    for (pts, after) in [(1.0, None), (1.0 + FRAME, Some(1.0))] {
        assert!((second.cache).keep(made(0), decoded(pts, after, 400), kept_at));
    }
    second.cache.keyframe(made(0), 1.0, Some(4.0));

    let before = files
        .join(&mut second, Some("a".into()))
        .expect("another's");
    assert!(Arc::ptr_eq(&first.cache, &second.cache));
    assert_eq!(before.taker, second.taker, "as the one it was");
    second.cache.open_for(second.taker, made(0));
    before.cache.move_to(&second.cache);
    assert!(second.cache.has(made(0), 1.0) && second.cache.has(made(0), 1.0 + FRAME));
    assert_eq!(second.cache.keyframes(), [(1.0, Some(4.0)), (4.0, None)]);
    let found = second.cache.find_for(first.taker, made(0), 1.0, 1);
    assert!(found.is_some(), "the other's now too");

    assert!(before.cache.is_empty() && !before.cache.takes());
    let late = decoded(2.0, None, 400);
    assert!(!before.cache.keep(made(0), late, kept_at), "moved on");
    // Of its seek before, they go first once it seeks on.
    drop(second.cache.set_bound(2 * 400));
    let on = of(second.taker, 4, 9.0);
    assert!((second.cache).keep(made(0), decoded(9.0, None, 400), on));
    assert!(second.cache.has(made(0), 9.0) && second.cache.len() == 2);
}

/// Frames no player makes so in the cache they move to aren't kept there, nor
/// those it has no room for.
#[test]
fn frames_moved_where_none_take_them_or_there_is_no_room_go() {
    let from = |made: Made| {
        let cache = FrameCache::new(8 * 400);
        cache.open_for(2, made);
        for pts in [1.0, 2.0] {
            assert!(cache.keep(made, decoded(pts, None, 400), of(2, 1, 1.0)));
        }
        cache.keyframe(made, 1.0, None);
        cache
    };
    let to = FrameCache::new(400);
    to.open_for(1, made(0));
    from(made(1)).move_to(&to);
    assert!(to.is_empty() && to.keyframes().is_empty(), "another pick's");
    from(made(0)).move_to(&to);
    assert!(to.has(made(0), 1.0), "the nearest");
    assert_eq!((to.len(), to.used()), (1, 400));
}

/// Where there is room for one of the frames moved, that of the later seek
/// stays.
#[test]
fn frames_moved_stay_as_important_as_they_were() {
    let from = FrameCache::new(8 * 400);
    from.open_for(2, made(0));
    for (seek, pts) in [(1, 1.0), (2, 5.0)] {
        assert!(from.keep(made(0), decoded(pts, None, 400), of(2, seek, pts)));
    }
    let to = FrameCache::new(400);
    to.open_for(2, made(0));
    from.move_to(&to);
    assert!(to.has(made(0), 5.0) && to.len() == 1);
}

/// A player let go of before it joins the cache of its file leaves nothing
/// there, and one that joined leaves it.
#[test]
fn a_player_gone_leaves_no_cache_of_its_file() {
    let mut files = files(Sharing::SHARED);
    drop(Joined::alone());
    assert_eq!((files.len(), files.needs_balance()), (0, false));
    let mut joined = Joined::alone();
    assert!(
        files.join(&mut joined, Some("a".into())).is_none(),
        "its own"
    );
    drop(files.balance());
    // A thread of it holds the cache still.
    let held = joined.clone();
    drop(joined);
    assert_eq!((files.len(), files.needs_balance()), (0, true));
    let next = files.joined(Some("a".into()));
    assert!(!Arc::ptr_eq(&next.cache, &held.cache), "afresh");
}

/// The pictures of frames a cache lets go of as the memory is divided come
/// back, for the app to drop away from what draws.
#[test]
fn pictures_let_go_of_as_the_memory_is_divided_come_back() {
    let mut files = Files::with_budget(Sharing::SHARED, CACHE_BYTES);
    let joined = files.joined(None);
    joined.cache.open_for(joined.taker, made(0));
    joined.cache.drawn_now();
    drop(files.balance());
    let kept = decoded(1.0, None, CACHE_BYTES / 2);
    let id = kept.picture.id();
    assert!((joined.cache).keep(made(0), kept, of(joined.taker, 1, 1.0)));
    assert!(files.set_pressure(Pressure::Warning).is_empty(), "room yet");
    let gone = files.set_pressure(Pressure::Critical);
    assert_eq!(gone.iter().map(Picture::id).collect::<Vec<_>>(), [id]);
    assert!(joined.cache.is_empty());
}

/// A picture let go of to make room for another is dropped once the
/// cache's lock is let go of, not while it's held, as one on the GPU takes
/// a while to go.
#[test]
fn a_picture_let_go_of_is_dropped_once_the_lock_is() {
    let cache = FrameCache::new(64);
    cache.open(made(0));
    let first = decoded(0.0, None, 64);
    let Picture::Image(image) = &first.picture else {
        unreachable!("a picture in memory");
    };
    let image = Arc::downgrade(image);
    assert!(cache.keep(made(0), first, keeper_at(0, 1, 0.0)));
    {
        let mut kept = cache.lock();
        kept.saw(0, 2);
        assert!(kept.keep(0, decoded(1.0, None, 64), keeper_at(0, 2, 1.0)));
        assert!(!kept.frames.contains_key(&(0, Time(0.0))), "let go of");
        assert!(image.upgrade().is_some(), "dropped under the lock");
    }
    assert!(image.upgrade().is_none(), "dropped once it's let go of");
}

/// Files of their own keeping `budget` bytes of frames in all.
fn budgeted(budget: usize) -> Files {
    Files::with_budget(Sharing::SHARED, budget)
}

/// `n` caches of their own, of `files`, each taking frames for its one
/// player, drawn one after another.
fn taking(files: &mut Files, n: usize) -> Vec<Joined> {
    let joined: Vec<Joined> = (0..n).map(|_| files.joined(None)).collect();
    for one in &joined {
        one.cache.open_for(one.taker, made(0));
        one.cache.drawn_now();
    }
    drop(files.balance());
    joined
}

/// The bound of each of `caches`.
fn bounds(caches: &[Joined]) -> Vec<usize> {
    caches.iter().map(|one| one.cache.usage().1).collect()
}

#[test]
fn caches_within_their_budget_keep_as_much_as_they_would_alone() {
    let caches = taking(&mut budgeted(3 * CACHE_BYTES), 3);
    assert_eq!(bounds(&caches), [CACHE_BYTES; 3]);
    assert!(caches.iter().all(|one| !one.cache.is_short()));
}

/// Over their budget, a cache playing keeps its whole bound, then those
/// drawn latest; one drawn earliest keeps none, and lets go of its frames.
/// Drawn later, it keeps more. One let go of leaves its share to those
/// left.
#[test]
fn caches_over_their_budget_keep_least_where_paused_and_drawn_earliest() {
    let mut files = budgeted(2 * CACHE_BYTES);
    let caches = taking(&mut files, 3);
    let [playing, early, late] = &caches[..] else {
        unreachable!("three");
    };
    assert_eq!(
        bounds(&caches),
        [0, CACHE_BYTES, CACHE_BYTES],
        "drawn first"
    );
    let frame = decoded(0.0, None, 64);
    assert!(
        early
            .cache
            .keep(made(0), frame, keeper_at(early.taker, 1, 0.0))
    );
    playing.cache.play_for(playing.taker, Some(1.0), 0.0);
    drop(files.balance());
    assert_eq!(bounds(&caches), [CACHE_BYTES, 0, CACHE_BYTES]);
    assert_eq!(early.cache.usage().0, 0, "its frames let go of");
    assert!(early.cache.is_short() && !late.cache.is_short());
    early.cache.drawn_now();
    drop(files.balance());
    assert_eq!(
        bounds(&caches),
        [CACHE_BYTES, CACHE_BYTES, 0],
        "drawn again"
    );
    // One that takes no frames keeps least.
    early.cache.close_for(early.taker);
    drop(files.balance());
    assert_eq!(
        bounds(&caches),
        [CACHE_BYTES, 0, CACHE_BYTES],
        "taking none"
    );
    let mut caches = caches;
    drop(caches.remove(0));
    assert!(files.needs_balance());
    drop(files.balance());
    assert_eq!(bounds(&caches), [CACHE_BYTES; 2], "one let go of");
}

/// Under memory pressure caches keep less: half the budget at a warning,
/// a quarter once it's critical, those drawn latest keeping theirs; and as
/// much as before once it's over.
#[test]
fn memory_pressure_shrinks_the_caches_till_its_over() {
    let mut files = budgeted(4 * CACHE_BYTES);
    let caches = taking(&mut files, 4);
    assert_eq!(bounds(&caches), [CACHE_BYTES; 4]);
    drop(files.set_pressure(Pressure::Warning));
    assert_eq!(bounds(&caches), [0, 0, CACHE_BYTES, CACHE_BYTES]);
    drop(files.set_pressure(Pressure::Critical));
    assert_eq!(bounds(&caches), [0, 0, 0, CACHE_BYTES]);
    drop(files.set_pressure(Pressure::Normal));
    assert_eq!(bounds(&caches), [CACHE_BYTES; 4], "over");
}

#[test]
fn the_budget_is_a_quarter_of_the_machines_memory_and_never_less_than_one_players() {
    assert_eq!(budget_of(16 << 30), 4 << 30);
    assert_eq!(budget_of(1 << 30), CACHE_BYTES);
    assert_eq!(budget_of(0), CACHE_BYTES, "none known");
    assert!(machine_memory() >= 1 << 30, "{}", machine_memory());
}
