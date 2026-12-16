use std::collections::{BTreeMap, BTreeSet};

use hegel::TestCase;
use hegel::generators as gs;

use super::tests::{decoded, made};
use super::*;

#[hegel::test]
fn frames_kept_add_up_to_no_more_than_the_bound(tc: TestCase) {
    let bound = 4 * tc.draw(gs::integers::<usize>().min_value(1).max_value(64));
    let cache = FrameCache::new(bound);
    cache.open(made(0));
    let steps = tc.draw(
        gs::vecs(gs::tuples!(
            gs::integers::<u8>().max_value(3),
            gs::integers::<u16>().max_value(40),
            gs::integers::<usize>().min_value(1).max_value(24),
            gs::integers::<u64>().max_value(3),
            gs::integers::<u16>().max_value(40),
        ))
        .max_size(80),
    );
    let (mut open, mut seek) = (0, 1);
    for (what, at, size, back, around) in steps {
        let pts = f64::from(at) / 16.0;
        let bytes = 4 * size;
        match what {
            0 => {
                // Where a seek after any before went: kept if it fits.
                seek += 1;
                let again = cache.kept.lock().frames.contains_key(&(0, Time(pts)));
                let keeper = Keeper {
                    taker: 0,
                    seek,
                    around: pts,
                    playing: false,
                };
                let kept = cache.keep(made(0), decoded(pts, None, bytes), keeper);
                let fits = (again || bytes <= bound) && open == 0;
                assert_eq!(kept, fits, "the playhead's frame is kept if it fits, or is");
            }
            1 => {
                let keeper = Keeper {
                    taker: 0,
                    seek: seek - back.min(seek),
                    around: f64::from(around) / 16.0,
                    playing: false,
                };
                cache.keep(made(0), decoded(pts, Some(pts - 0.0625), bytes), keeper);
            }
            2 => {
                seek += back;
                cache.find(made(0), pts, seek);
            }
            _ => {
                open = back % 2;
                cache.open(made(open));
            }
        }
        let kept = cache.kept.lock();
        let total: usize = kept.frames.values().map(|entry| entry.bytes).sum();
        assert_eq!(kept.used, total);
        assert!(kept.used <= bound, "{} over {bound}", kept.used);
    }
}

#[hegel::test]
fn a_run_kept_is_found_as_an_exact_seek_finds_it(tc: TestCase) {
    let duration = tc.draw(gs::floats::<f64>().min_value(0.01).max_value(0.5));
    let gaps = tc.draw(
        gs::vecs(gs::floats::<f64>().min_value(0.005).max_value(0.6))
            .min_size(1)
            .max_size(40),
    );
    let mut times = vec![tc.draw(gs::floats::<f64>().min_value(0.0).max_value(10.0))];
    for gap in &gaps {
        times.push(times.last().unwrap() + gap);
    }
    let first = tc.draw(gs::integers::<usize>().max_value(times.len() - 1));
    let last = tc.draw(
        gs::integers::<usize>()
            .min_value(first)
            .max_value(times.len() - 1),
    );

    let cache = FrameCache::new(usize::MAX);
    cache.open(made(0));
    for k in first..=last {
        let mut frame = decoded(times[k], k.checked_sub(1).map(|before| times[before]), 4);
        frame.duration = duration;
        assert!(cache.keep(
            made(0),
            frame,
            Keeper {
                taker: 0,
                seek: 1,
                around: 0.0,
                playing: false,
            }
        ));
    }
    let asked = tc.draw(
        gs::vecs(
            gs::floats::<f64>()
                .min_value(times[0] - 1.0)
                .max_value(times[times.len() - 1] + 1.0),
        )
        .max_size(20),
    );
    let (from, to) = (times[first] - 1.0, times[last] + 1.0);
    let gaps = cache.gaps(made(0), from, to);
    for time in asked {
        // An exact seek shows the first frame showing till past it, from
        // the first frame's time.
        let shown = times.iter().position(|&pts| pts + duration > time);
        let expected = shown
            .filter(|&k| (first..=last).contains(&k) && (k > 0 || time >= times[0]))
            .map(|k| times[k]);
        let found = cache.find(made(0), time, 1).map(|found| found.pts);
        assert_eq!(found, expected, "at {time}");
        if (from..to).contains(&time) {
            let in_gap = gaps
                .iter()
                .any(|&(start, end)| (start..end).contains(&time));
            assert_eq!(in_gap, found.is_none(), "at {time}, gaps {gaps:?}");
        }
    }
}

/// What letting go of frames to make room for one left before: those
/// wanted least went first, each found by ranking all left, while they
/// were wanted less than it; and whether it was kept.
fn made_room_as_before(
    kept: &Kept,
    slot: usize,
    decoded: &Decoded,
    keeper: Keeper,
) -> (bool, BTreeSet<(usize, Time)>) {
    let key = (slot, Time(decoded.pts));
    let left = || kept.frames.keys().copied().collect();
    let bytes = decoded.picture.bytes();
    if kept.frames.contains_key(&key) {
        return (true, left());
    }
    if bytes > kept.bound {
        return (false, left());
    }
    let playheads = kept.playheads();
    let rank = kept.rank(keeper.stamp(decoded.pts), key, &playheads);
    let mut frames: BTreeMap<_, _> = (kept.frames.iter())
        .map(|(&key, entry)| (key, (entry.stamp, entry.bytes)))
        .collect();
    let mut used = kept.used;
    while used + bytes > kept.bound {
        let least = (frames.iter())
            .map(|(&key, &(stamp, _))| (key, kept.rank(stamp, key, &playheads)))
            .min_by_key(|&(_, rank)| rank);
        let Some((gone, _)) = least.filter(|&(_, least)| least < rank) else {
            return (false, frames.into_keys().collect());
        };
        used -= frames.remove(&gone).expect("kept").1;
    }
    frames.insert(key, (keeper.stamp(decoded.pts), bytes));
    (true, frames.into_keys().collect())
}

/// Room's made for a frame as before: by letting go of the frames wanted
/// least first, each ranked once now. And the frames kept while playing,
/// let go of once no playhead reaches them, are those stamped so.
#[hegel::test(test_cases = 300)]
fn room_is_made_by_letting_go_of_the_frames_wanted_least(tc: TestCase) {
    let bound = 4 * tc.draw(gs::integers::<usize>().min_value(4).max_value(64));
    let cache = FrameCache::new(bound);
    for taker in 0..3 {
        cache.open_for(taker, made(0));
    }
    let steps = tc.draw(
        gs::vecs(gs::tuples!(
            gs::integers::<u64>().max_value(2),
            gs::integers::<u16>().max_value(12),
            gs::integers::<usize>().min_value(1).max_value(24),
            gs::integers::<u8>().max_value(2),
            gs::integers::<u16>().max_value(12),
            gs::integers::<u64>().max_value(3),
        ))
        .max_size(60),
    );
    for (taker, at, size, how, around, seek) in steps {
        let (pts, around) = (f64::from(at) / 16.0, f64::from(around) / 16.0);
        let keeper = Keeper {
            taker,
            seek,
            around,
            playing: how == 1,
        };
        match how {
            0 | 1 => {
                let mut kept = cache.kept.lock();
                kept.saw(taker, seek);
                let decoded = decoded(pts, None, 4 * size);
                let (keeps, left) = made_room_as_before(&kept, 0, &decoded, keeper);
                assert_eq!(kept.keep(0, decoded, keeper), keeps);
                assert_eq!(kept.frames.keys().copied().collect::<BTreeSet<_>>(), left);
            }
            _ => {
                let rate = (seek % 2 == 0).then_some(1.0);
                cache.play_for(taker, rate, around);
                cache.keep(made(0), decoded(pts, None, 4 * size), keeper);
                cache.find_for(taker, made(0), pts, seek);
            }
        }
        let kept = cache.kept.lock();
        let playing: BTreeSet<_> = (kept.frames.iter())
            .filter(|(_, entry)| entry.stamp.playing)
            .map(|(&key, _)| key)
            .collect();
        assert_eq!(kept.playing, playing);
    }
}

/// Caches share their budget: each keeps the bound it wants, where they
/// fit; else they keep the whole budget, none more than it wants, and one
/// keeps less than it wants only where each wanted less keeps none.
#[hegel::test]
fn caches_share_their_budget_those_wanted_least_keeping_least(tc: TestCase) {
    let wants: Vec<Want> = tc
        .draw(
            gs::vecs(gs::tuples!(
                gs::integers::<usize>().max_value(8),
                gs::booleans(),
                gs::booleans(),
                gs::integers::<u64>().max_value(6),
            ))
            .max_size(12),
        )
        .into_iter()
        .map(|(bytes, takes, playing, drawn)| Want {
            bytes: bytes * 1000,
            takes,
            playing,
            drawn,
        })
        .collect();
    let budget = tc.draw(gs::integers::<usize>().max_value(60_000));
    let bounds = share(budget, &wants);
    let all: usize = wants.iter().map(|want| want.bytes).sum();
    if all <= budget {
        let alone: Vec<usize> = wants.iter().map(|want| want.bytes).collect();
        assert_eq!(bounds, alone);
        return;
    }
    assert_eq!(bounds.iter().sum::<usize>(), budget, "all of it kept");
    for (at, (want, &bound)) in wants.iter().zip(&bounds).enumerate() {
        assert!(bound <= want.bytes, "{bound} of {want:?}");
        if bound == want.bytes {
            continue;
        }
        for (other, (less, &kept)) in wants.iter().zip(&bounds).enumerate() {
            let wanted_less =
                less.rank() < want.rank() || (less.rank() == want.rank() && other > at);
            assert!(
                !wanted_less || kept == 0,
                "{less:?} keeps {kept}, {want:?} {bound}"
            );
        }
    }
}
