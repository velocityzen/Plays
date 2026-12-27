use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// The length of the file played.
const LENGTH: f64 = 60.0;

fn time(tc: &TestCase) -> f64 {
    tc.draw(gs::floats::<f64>().min_value(0.0).max_value(LENGTH))
}

fn point(tc: &TestCase) -> LoopPoint {
    match tc.draw(gs::booleans()) {
        true => LoopPoint::A,
        false => LoopPoint::B,
    }
}

/// Played on, sought, turned on and off, and its points set and dragged in
/// any order, a file never goes back but at B while the loop is on, to A,
/// which is always before it; and it's never played on past a B it plays
/// up to.
#[hegel::test]
fn a_file_goes_back_only_from_b_to_an_a_before_it(tc: TestCase) {
    let mut ab_loop = AbLoop::Unset;
    let mut position = 0.0;
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(20)) {
        match tc.draw(gs::integers::<u8>().max_value(6)) {
            0 => {
                let before = ab_loop;
                ab_loop = ab_loop.turned(!before.is_on()).unwrap_or(before);
                assert_eq!(ab_loop.points(), before.points());
                assert_eq!(ab_loop.is_on(), before.is_set() && !before.is_on());
            }
            1 | 2 => {
                let (point, at, before) = (point(&tc), time(&tc), ab_loop);
                if let Some(set) = ab_loop.with_point(point, at) {
                    ab_loop = set;
                    let (a, b) = set.points();
                    let kept = before.point(point.other());
                    assert!(
                        [a, b].contains(&Some(at)) && [a, b].contains(&kept),
                        "{set:?}"
                    );
                    assert_eq!(set.is_on(), before.is_on());
                }
            }
            3 => {
                position = time(&tc);
                ab_loop = ab_loop.sought(position);
            }
            4 => {
                let (point, before) = (point(&tc), ab_loop);
                let (moved, held) = ab_loop.moved(point, time(&tc));
                ab_loop = moved;
                assert_eq!(ab_loop.is_set(), before.is_set(), "none more or less");
                let still = before.point(point.other());
                assert_eq!(ab_loop.point(held.other()), still, "the other stays");
                let (a, b) = ab_loop.points();
                assert!(b.is_none_or(|b| b <= LENGTH) && a.is_none_or(|a| a >= 0.0));
            }
            _ => position = (position + time(&tc) / 10.0).min(LENGTH),
        }
        if let (Some(a), Some(b)) = ab_loop.points() {
            assert!(b - a >= MIN_PART, "{ab_loop:?}");
        }
        let ended = position >= LENGTH;
        let (now, back_to) = ab_loop.played(position, ended);
        assert_eq!(now.points(), ab_loop.points(), "playing sets no point");
        if let Some(a) = back_to {
            assert!(now.is_on(), "{now:?}");
            let (_, b) = now.points();
            assert_eq!(now.points().0, Some(a));
            assert!(ended || b.is_some_and(|b| position >= b), "{now:?}");
            assert!(a < position, "it goes back: {now:?} at {position}");
            position = a;
        }
        ab_loop = now;
        // Once looked at, it's before B, or was taken past it.
        if ab_loop.repeats() {
            assert!(ab_loop.points().1.is_some_and(|b| position < b));
        }
    }
}
