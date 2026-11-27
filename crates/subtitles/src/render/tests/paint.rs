use super::*;

fn bounds(left: f32, top: f32, right: f32, bottom: f32) -> Bounds<Pixels> {
    Bounds::from_corners(point(px(left), px(top)), point(px(right), px(bottom)))
}

#[test]
fn what_is_clipped_shows_within_a_rectangle_or_around_it_in_bands() {
    let window = bounds(0.0, 0.0, 100.0, 50.0);
    let inner = bounds(10.0, 20.0, 30.0, 40.0);
    assert_eq!(masks(inner, false, window), [inner]);
    let around = |inner| masks(inner, true, window);
    assert_eq!(
        around(inner),
        [
            bounds(0.0, 0.0, 100.0, 20.0),
            bounds(0.0, 40.0, 100.0, 50.0),
            bounds(0.0, 20.0, 10.0, 40.0),
            bounds(30.0, 20.0, 100.0, 40.0),
        ]
    );
    // Only what's within: past the edges, none above, below or left.
    assert_eq!(
        around(bounds(-5.0, -5.0, 30.0, 60.0)),
        [bounds(30.0, 0.0, 100.0, 50.0)]
    );
    // Nothing in it, or all outside: everything, in bands.
    for empty in [
        bounds(10.0, 20.0, 10.0, 20.0),
        bounds(200.0, 10.0, 300.0, 20.0),
    ] {
        let bands = around(empty);
        let area: f32 = bands
            .iter()
            .map(|band| f32::from(band.size.width) * f32::from(band.size.height))
            .sum();
        assert_eq!(area, 100.0 * 50.0, "{empty:?}");
        assert!(
            bands
                .iter()
                .all(|band| band.intersect(&empty).size.width <= px(0.)
                    || band.intersect(&empty).size.height <= px(0.))
        );
    }
    // All of it covered: nothing.
    assert_eq!(around(bounds(-1.0, -1.0, 101.0, 51.0)), []);
}
