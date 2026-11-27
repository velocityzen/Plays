use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// A rectangle with whole-pixel corners, so areas add up exactly; its
/// corners in any order, and empty sometimes.
#[hegel::composite]
fn rectangle(tc: &TestCase) -> Bounds<Pixels> {
    let corner = || f32::from(tc.draw(gs::integers::<i16>().min_value(-40).max_value(140)));
    let (x1, y1, x2, y2) = (corner(), corner(), corner(), corner());
    Bounds::from_corners(
        point(px(x1.min(x2)), px(y1.min(y2))),
        point(px(x1.max(x2)), px(y1.max(y2))),
    )
}

fn area(bounds: &Bounds<Pixels>) -> f32 {
    f32::from(bounds.size.width).max(0.0) * f32::from(bounds.size.height).max(0.0)
}

#[hegel::test]
fn what_shows_around_a_clip_is_the_rest_of_the_window(tc: TestCase) {
    let inner = tc.draw(rectangle());
    let outer = tc.draw(rectangle());
    assert_eq!(masks(inner, false, outer).collect::<Vec<_>>(), [inner]);
    let bands: Vec<_> = masks(inner, true, outer).collect();
    assert!(bands.len() <= 4);
    for (at, band) in bands.iter().enumerate() {
        assert!(area(band) > 0.0, "{band:?}");
        assert_eq!(band.intersect(&outer), *band, "within the window");
        assert_eq!(area(&band.intersect(&inner)), 0.0, "none within the clip");
        for other in &bands[at + 1..] {
            assert_eq!(area(&band.intersect(other)), 0.0, "{band:?} and {other:?}");
        }
    }
    let covered: f32 = bands.iter().map(area).sum();
    assert_eq!(covered, area(&outer) - area(&inner.intersect(&outer)));
}
