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

/// As close as f32's rounding of PQ leaves two lights the curves take the
/// same way.
fn alike(a: f32, b: f32) -> bool {
    (a - b).abs() <= 2e-3 * a.abs().max(b.abs()).max(1e-3)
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
    for (&x, &y) in all.iter().zip(&fitted) {
        // BT.2390's black, raised to the screen's, still lifts its peak a
        // little, the more the brighter the video: on an SDR screen, a
        // 1000-nit video's by 0.04%, and one at PQ's peak by 0.45%.
        assert!(
            y <= headroom * (1.0 + 5e-3),
            "{curve:?}: {x} became {y}, over {headroom}"
        );
        assert!(y >= 0.0, "{curve:?}: {x} became {y}");
    }
}

#[hegel::test]
fn the_params_are_the_fits(tc: TestCase) {
    let (curve, headroom, peak) = (curve(&tc), headroom(&tc), peak(&tc));
    let params = curve.params(headroom, peak);
    match curve.fitted(headroom, peak) {
        Fit::Reinhard(knee) => assert_eq!(params[..2], [1.0, knee]),
        Fit::Bt2390(fit) => {
            assert_eq!(params[..6], [[2.0].as_slice(), &fit.params()].concat());
            assert!(fit.knee >= 0.0 && fit.top > 0.0);
        }
        Fit::Shot(fit) => {
            assert_eq!(params[0], 3.0);
            assert_eq!(params[1..], fit.params()[1..]);
        }
    }
    assert!(
        params.iter().all(|p| p.is_finite()),
        "{curve:?}: {params:?}"
    );
}
