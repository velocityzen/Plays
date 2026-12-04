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

fn code(tc: &TestCase) -> u16 {
    tc.draw(gs::integers::<u16>().min_value(0).max_value(4095))
}

/// gpui's shaders are given what the `hdr` crate fits a shot's curve to:
/// the same numbers, to the bit, for any curve an RPU could give and any
/// screen, from a dim one to PQ's peak.
#[hegel::test]
fn gpui_fits_a_shots_curve_as_the_hdr_crate_does(tc: TestCase) {
    let count = tc.draw(
        gs::integers::<usize>()
            .min_value(0)
            .max_value(gpui::SHOT_CURVE_TRIMS + 2),
    );
    let trims: Vec<::hdr::Trim> = (0..count)
        .map(|_| ::hdr::Trim {
            target: code(&tc),
            codes: std::array::from_fn(|_| code(&tc)),
        })
        .collect();
    let curve = ShotCurve::new(
        std::array::from_fn(|_| code(&tc)),
        std::array::from_fn(|_| code(&tc)),
        code(&tc),
        &trims,
    );
    let display = tc.draw(gs::floats::<f32>().min_value(1.0).max_value(10_000.0));
    let gpui = gpui_shot_curve(&curve).shader_params(display);
    let hdr = curve.fitted(display).params();
    assert_eq!(gpui.map(f32::to_bits), hdr.map(f32::to_bits), "{curve:?}");
}

/// gpui's shaders are given what the `hdr` crate fits Plays' curves to: the
/// same numbers, to the bit, for any of them, any headroom macOS gives and
/// any video's peak, or none.
#[hegel::test]
fn gpui_fits_plays_curves_as_the_hdr_crate_does(tc: TestCase) {
    let curve = ToneCurve::ALL[tc.draw(
        gs::integers::<usize>()
            .min_value(0)
            .max_value(ToneCurve::ALL.len() - 1),
    )];
    let headroom = tc.draw(gs::floats::<f32>().min_value(1.0).max_value(16.0));
    let peak = tc.draw(gs::booleans()).then(|| nits(&tc));
    let gpui = gpui_tone_curve(curve).shader_params(headroom, peak);
    let hdr = curve.params(headroom, peak);
    assert_eq!(gpui.map(f32::to_bits), hdr.map(f32::to_bits), "{curve:?}");
}
