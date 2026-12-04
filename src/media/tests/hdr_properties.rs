use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Nits, from SDR white to PQ's peak.
fn nits(tc: &TestCase) -> f32 {
    tc.draw(gs::floats::<f32>().min_value(203.0).max_value(10_000.0))
}

fn unit(tc: &TestCase) -> f32 {
    tc.draw(gs::floats::<f32>().min_value(0.0).max_value(1.0))
}

#[hegel::test]
fn gpui_fits_a_scenes_curve_as_the_hdr_crate_does(tc: TestCase) {
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(15));
    let anchors: Vec<f32> = (0..count).map(|_| unit(&tc)).collect();
    let knee = [
        tc.draw(gs::floats::<f32>().min_value(0.0).max_value(0.95)),
        unit(&tc),
    ];
    let curve = SceneCurve::new(nits(&tc), nits(&tc), knee, &anchors).unwrap();
    let display = nits(&tc);
    let params = gpui_curve(&curve).shader_params(display);
    let Some(fitted) = curve.fitted(display) else {
        assert_eq!(params[0], 0.0, "a scene that fits");
        return;
    };
    assert_eq!(params[0], fitted.degree as f32);
    assert_eq!(params[1], curve.peak / 203.0);
    assert_eq!(params[2..4], fitted.knee);
    assert_eq!(
        params[4..4 + fitted.degree],
        fitted.points[1..=fitted.degree]
    );
}
