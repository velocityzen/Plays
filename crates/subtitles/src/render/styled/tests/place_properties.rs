use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Any area a few lines' worth across and down a picture, or off it.
#[hegel::composite]
fn area(tc: &TestCase) -> Area {
    let at = || gs::floats::<f32>().min_value(-100.0).max_value(500.0);
    let (left, top) = (tc.draw(at()), tc.draw(at()));
    let width = tc.draw(gs::floats::<f32>().min_value(0.0).max_value(300.0));
    let height = tc.draw(gs::floats::<f32>().min_value(0.0).max_value(100.0));
    Area {
        top,
        bottom: top + height,
        left,
        right: left + width,
    }
}

#[hegel::test]
fn areas_fitted_in_in_turn_never_overlap(tc: TestCase) {
    let mut used: Vec<Area> = Vec::new();
    for area in tc.draw(gs::vecs(area()).max_size(10)) {
        let up = tc.draw(gs::booleans());
        let clear = !used.iter().any(|other| area.overlaps(*other));
        let at = fit(area, &mut used, up);
        // Only up or down, as it says, only if it has to, and as tall.
        assert_eq!((at.left, at.right), (area.left, area.right));
        assert!(if up {
            at.top <= area.top
        } else {
            at.top >= area.top
        });
        if clear {
            assert_eq!(at, area);
        }
        // As tall as f32 keeps a height moved to another top: to a few
        // ulps of how far from 0 its sides are.
        let (height, now) = (area.bottom - area.top, at.bottom - at.top);
        let far = [area.top, area.bottom, at.top, at.bottom]
            .iter()
            .fold(1.0_f32, |far, side| far.max(side.abs()));
        assert!(
            (height - now).abs() <= 4.0 * f32::EPSILON * far,
            "{area:?} {at:?}"
        );
        assert!(used.contains(&at));
        assert!(used.is_sorted_by(|a, b| a.top <= b.top));
    }
    for (at, area) in used.iter().enumerate() {
        for other in &used[at + 1..] {
            assert!(!area.overlaps(*other), "{area:?} {other:?}");
        }
    }
}
