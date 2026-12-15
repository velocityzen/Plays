use hegel::TestCase;
use hegel::generators as gs;

use super::*;

fn unit(tc: &TestCase) -> f32 {
    tc.draw(gs::floats::<f32>().min_value(0.0).max_value(1.0))
}

/// Nits, from SDR white to PQ's peak.
fn nits(tc: &TestCase) -> f32 {
    tc.draw(
        gs::floats::<f32>()
            .min_value(REFERENCE_WHITE_NITS)
            .max_value(crate::PQ_PEAK_NITS),
    )
}

/// A screen a curve is made for, in nits: from a nit, as HDR10+ gives
/// whole ones, to PQ's peak.
fn target(tc: &TestCase) -> f32 {
    tc.draw(
        gs::floats::<f32>()
            .min_value(1.0)
            .max_value(crate::PQ_PEAK_NITS),
    )
}

/// Any curve HDR10+ could give, its anchors rising if `rising`.
fn curve(tc: &TestCase, rising: bool) -> SceneCurve {
    let count = tc.draw(gs::integers::<usize>().min_value(1).max_value(MOST_ANCHORS));
    let mut anchors: Vec<f32> = (0..count).map(|_| unit(tc)).collect();
    if rising {
        anchors.sort_by(f32::total_cmp);
    }
    let knee = [
        tc.draw(gs::floats::<f32>().min_value(0.0).max_value_exclusive(1.0)),
        unit(tc),
    ];
    SceneCurve::new(target(tc), nits(tc), knee, &anchors).unwrap()
}

/// A curve and a screen it doesn't fit on, dimmer than its target if
/// `dimmer`.
fn fitted(tc: &TestCase, rising: bool, dimmer: bool) -> (SceneCurve, f32, Fitted) {
    let curve = curve(tc, rising);
    let top = if dimmer { curve.target } else { curve.peak };
    let display = tc.draw(
        gs::floats::<f32>()
            .min_value(REFERENCE_WHITE_NITS.min(top))
            .max_value(top),
    );
    tc.assume(display < curve.peak);
    let fitted = curve.fitted(display).unwrap();
    (curve, display, fitted)
}

/// As close as rounding leaves the same point of a curve.
fn alike(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-4
}

#[hegel::test]
fn a_fitted_curve_goes_from_black_to_the_screens_peak_and_never_past_it(tc: TestCase) {
    let (_, _, fitted) = fitted(&tc, false, false);
    assert_eq!(fitted.at(0.0), 0.0);
    // The Bézier curve's last point is 1, which its sums keep to an ulp.
    assert!(
        (fitted.at(1.0) - 1.0).abs() <= f32::EPSILON,
        "{}",
        fitted.at(1.0)
    );
    let y = fitted.at(unit(&tc));
    assert!((0.0..=1.0 + 1e-6).contains(&y), "{y}");
}

#[hegel::test]
fn a_fitted_curve_has_no_seam_at_its_knee(tc: TestCase) {
    let (_, _, fitted) = fitted(&tc, false, false);
    let [knee_x, knee_y] = fitted.knee;
    assert!(alike(fitted.at(knee_x), knee_y));
    assert!(alike(fitted.at(knee_x + (1.0 - knee_x) * 1e-6), knee_y));
}

#[hegel::test]
fn rising_anchors_keep_light_in_order_on_a_screen_dimmer_than_the_target(tc: TestCase) {
    let (_, _, fitted) = fitted(&tc, true, true);
    let mut xs = [unit(&tc), unit(&tc)];
    xs.sort_by(f32::total_cmp);
    let [darker, brighter] = xs.map(|x| fitted.at(x));
    assert!(darker <= brighter + 1e-6, "{xs:?}: {darker} > {brighter}");
}

#[hegel::test]
fn a_fitted_knee_stays_in_the_square(tc: TestCase) {
    let (curve, _, fitted) = fitted(&tc, false, false);
    let [knee_x, knee_y] = fitted.knee;
    assert!((0.0..=curve.knee[0]).contains(&knee_x));
    assert!((0.0..=1.0).contains(&knee_y));
    let points = &fitted.points[..=fitted.degree];
    assert!(points.iter().all(|p| (0.0..=1.0).contains(p)), "{points:?}");
}

#[hegel::test]
fn bezier_is_de_casteljaus(tc: TestCase) {
    let points = tc.draw(
        gs::vecs(gs::floats::<f32>().min_value(0.0).max_value(1.0))
            .min_size(2)
            .max_size(17),
    );
    let t = unit(&tc);
    let mut by_lerps = points.clone();
    for k in 1..points.len() {
        for i in 0..points.len() - k {
            by_lerps[i] += (by_lerps[i + 1] - by_lerps[i]) * t;
        }
    }
    let curve = bezier(&points, t);
    assert!(alike(curve, by_lerps[0]), "{curve} against {}", by_lerps[0]);
}

#[hegel::test]
fn a_curves_table_fits_light_under_the_headroom(tc: TestCase) {
    let curve = curve(&tc, false);
    let headroom = tc.draw(gs::floats::<f32>().min_value(1.0).max_value(16.0));
    let table = CurveTable::new(&curve, headroom);
    assert_eq!(
        table.is_some(),
        curve.peak > headroom * REFERENCE_WHITE_NITS
    );
    if let Some(table) = table {
        let light = tc.draw(gs::floats::<f32>().min_value(0.0).max_value(100.0));
        let y = table.tone(light);
        // Within what `tests/curve.rs` finds the table off by, and what its
        // straight steps can be off by where the curve bends sharply.
        let fitted = curve.fitted(headroom * REFERENCE_WHITE_NITS).unwrap();
        let exact = fitted.at(light * REFERENCE_WHITE_NITS / curve.peak) * headroom;
        let slack = 1e-6 + 1e-4 * exact + fitted.table_off_by(headroom);
        assert!((y - exact).abs() <= slack, "{light}: {y}, not {exact}");
    }
}
