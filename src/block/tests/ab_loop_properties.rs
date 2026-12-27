use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// The length of the file played.
const LENGTH: f64 = 60.0;

fn time(tc: &TestCase) -> f64 {
    tc.draw(gs::floats::<f64>().min_value(0.0).max_value(LENGTH))
}

/// Played on, sought and set to repeat any part in any order, a file never
/// goes back but at B, to A, which is always before it; and it's never
/// played on past a B it plays up to.
#[hegel::test]
fn a_file_goes_back_only_from_b_to_an_a_before_it(tc: TestCase) {
    let mut ab_loop = AbLoop::Off;
    let mut position = 0.0;
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(20)) {
        match tc.draw(gs::integers::<u8>().max_value(6)) {
            0 => ab_loop = ab_loop.marked(position),
            1 => ab_loop = ab_loop.with_a(time(&tc)),
            2 => ab_loop = ab_loop.with_b(time(&tc)).unwrap_or(ab_loop),
            3 => {
                position = time(&tc);
                ab_loop = ab_loop.sought(position);
            }
            4 => {
                let (a, b) = ab_loop.points();
                let is_a = tc.draw(gs::booleans());
                let point = if is_a { LoopPoint::A } else { LoopPoint::B };
                ab_loop = ab_loop.moved(point, time(&tc));
                let (new_a, new_b) = ab_loop.points();
                let set = |point: Option<f64>| point.is_some();
                assert_eq!(
                    (set(new_a), set(new_b)),
                    (set(a), set(b)),
                    "none more or less"
                );
                let still = if is_a { new_b == b } else { new_a == a };
                assert!(still, "the other stays: {ab_loop:?}");
                assert!(new_b.is_none_or(|b| b <= LENGTH) && new_a.is_none_or(|a| a >= 0.0));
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
