use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::PQ_PEAK_NITS;

fn curve(tc: &TestCase) -> ToneCurve {
    ToneCurve::ALL[tc.draw(
        gs::integers::<usize>()
            .min_value(0)
            .max_value(ToneCurve::ALL.len() - 1),
    )]
}

/// A screen's headroom, as much as macOS gives.
fn headroom(tc: &TestCase) -> f32 {
    tc.draw(gs::floats::<f32>().min_value(1.0).max_value(16.0))
}

/// A video's peak in nits, if it says, from reference white to PQ's.
fn peak(tc: &TestCase) -> Option<f32> {
    tc.draw(gs::booleans()).then(|| {
        tc.draw(
            gs::floats::<f32>()
                .min_value(REFERENCE_WHITE_NITS)
                .max_value(PQ_PEAK_NITS),
        )
    })
}

/// Light relative to SDR white (203 nits) by `fit` under `headroom`, to
/// light relative to the screen's.
fn light(fit: &Fit, x: f32, headroom: f32, peak: Option<f32>) -> f32 {
    match fit {
        Fit::Reinhard(knee) => crate::reinhard(
            x,
            *knee,
            headroom,
            peak.map(|nits| nits / REFERENCE_WHITE_NITS),
        ),
        Fit::Bt2390(fit) => fit.light(x),
        Fit::Shot(fit) => fit.light(x),
    }
}

/// As close as f32's rounding of PQ, a few ulps through its powers, leaves
/// two lights the curves take the same way: a hundred ulps. BT.2390's have
/// been seen to need a quarter of it.
fn alike(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-5 * a.abs().max(b.abs()).max(1e-3)
}

#[hegel::test]
fn every_curve_keeps_lights_order_and_fits_the_headroom(tc: TestCase) {
    let (curve, headroom, peak) = (curve(&tc), headroom(&tc), peak(&tc));
    let fit = curve.fitted(headroom, peak);
    let mut all = tc.draw(gs::vecs(gs::floats::<f32>().min_value(0.0).max_value(60.0)));
    all.sort_by(f32::total_cmp);
    let fitted: Vec<f32> = all
        .iter()
        .map(|&x| light(&fit, x, headroom, peak))
        .collect();
    assert!(
        fitted
            .windows(2)
            .all(|pair| pair[0] <= pair[1] || alike(pair[0], pair[1])),
        "{curve:?} under {headroom} of {peak:?}: {all:?} became {fitted:?}"
    );
    // BT.2390's black, raised to the screen's, still lifts its peak a
    // little, the more the brighter the video: on an SDR screen, a 1000-nit
    // video's by 0.04%, and one at PQ's peak by 0.45%. The others reach
    // the headroom but for rounding.
    let over = if matches!(fit, Fit::Bt2390(_)) {
        5e-3
    } else {
        1e-4
    };
    for (&x, &y) in all.iter().zip(&fitted) {
        assert!(
            y <= headroom * (1.0 + over),
            "{curve:?}: {x} became {y}, over {headroom}"
        );
        assert!(y >= 0.0, "{curve:?}: {x} became {y}");
    }
}

/// Whatever the screen and the video, the params are numbers, and
/// BT.2390's knee and top in range. How they're laid out is
/// `params_say_which_curve_they_are`'s.
#[hegel::test]
fn the_params_are_finite(tc: TestCase) {
    let (curve, headroom, peak) = (curve(&tc), headroom(&tc), peak(&tc));
    let params = curve.params(headroom, peak);
    if let Fit::Bt2390(fit) = curve.fitted(headroom, peak) {
        assert!(fit.knee >= 0.0 && fit.top > 0.0, "{fit:?}");
    }
    assert!(
        params.iter().all(|p| p.is_finite()),
        "{curve:?}: {params:?}"
    );
}
