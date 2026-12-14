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
