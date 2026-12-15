use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// A screen's headroom, as much as macOS gives.
fn headroom(tc: &TestCase) -> f32 {
    tc.draw(gs::floats::<f32>().min_value(1.0).max_value(16.0))
}

/// A video's peak, relative to SDR white, from reference white to PQ's.
fn peak(tc: &TestCase, at_least: f32) -> f32 {
    tc.draw(
        gs::floats::<f32>()
            .min_value(at_least)
            .max_value(PQ_PEAK_NITS / REFERENCE_WHITE_NITS),
    )
}

/// Brightness, from black to far past PQ's peak.
fn brightness(tc: &TestCase) -> f32 {
    tc.draw(gs::floats::<f32>().min_value(0.0).max_value(100.0))
}

/// As close as rounding leaves two values the curve takes the same way.
fn alike(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-5 * a.abs().max(b.abs()).max(1.0)
}

#[hegel::test]
fn brightness_keeps_its_order_and_fits_the_headroom(tc: TestCase) {
    let headroom = headroom(&tc);
    let peak = tc.draw(gs::booleans()).then(|| peak(&tc, 1.0));
    let mut all = tc.draw(gs::vecs(
        gs::floats::<f32>().min_value(0.0).max_value(100.0),
    ));
    all.sort_by(f32::total_cmp);
    let curved: Vec<f32> = all.iter().map(|&x| tone_curve(x, headroom, peak)).collect();
    assert!(
        curved
            .windows(2)
            .all(|pair| pair[0] <= pair[1] || alike(pair[0], pair[1])),
        "{all:?} became {curved:?}"
    );
    for (&x, &y) in all.iter().zip(&curved) {
        assert!(y <= headroom, "{x} became {y}, over {headroom}");
        assert!(y <= x || alike(x, y), "{x} brightened to {y}");
        if x <= KNEE * headroom {
            assert_eq!(x, y, "under the knee");
        }
    }
}

#[hegel::test]
fn a_known_peak_reaches_the_headroom_there_and_only_there(tc: TestCase) {
    let headroom = headroom(&tc);
    let peak = peak(&tc, headroom);
    assert!(alike(tone_curve(peak, headroom, Some(peak)), headroom));
    // Anywhere from the knee to just short of the peak is under it, often
    // as near the peak as that.
    let knee = KNEE * headroom;
    let short = tc.draw(hegel::one_of!(
        gs::just(0.99),
        gs::floats::<f32>().min_value(0.0).max_value(0.99)
    ));
    let under = knee + (peak - knee) * short;
    assert!(tone_curve(under, headroom, Some(peak)) < headroom);
    let over = peak + brightness(&tc);
    assert!(alike(tone_curve(over, headroom, Some(peak)), headroom));
}

#[hegel::test]
fn a_peak_under_the_headroom_leaves_brightness_alone(tc: TestCase) {
    let headroom = headroom(&tc);
    let peak = tc.draw(gs::floats::<f32>().min_value(0.5).max_value(headroom));
    let x = tc.draw(gs::floats::<f32>().min_value(0.0).max_value(headroom));
    assert!(alike(tone_curve(x, headroom, Some(peak)), x));
}

#[hegel::test]
fn brighter_masters_leave_more_room(tc: TestCase) {
    let headroom = headroom(&tc);
    let dimmer = peak(&tc, 1.0);
    let brighter = peak(&tc, dimmer);
    let x = brightness(&tc);
    let (from_brighter, from_dimmer) = (
        tone_curve(x, headroom, Some(brighter)),
        tone_curve(x, headroom, Some(dimmer)),
    );
    assert!(
        from_brighter <= from_dimmer || alike(from_brighter, from_dimmer),
        "{x}: {from_brighter} from {brighter}, {from_dimmer} from {dimmer}"
    );
}

#[hegel::test]
fn a_peak_under_sdr_white_curves_as_sdr_whites_does(tc: TestCase) {
    let headroom = headroom(&tc);
    let under = tc.draw(gs::floats::<f32>().min_value(0.0).max_value(1.0));
    let x = brightness(&tc);
    assert_eq!(
        tone_curve(x, headroom, Some(under)),
        tone_curve(x, headroom, Some(1.0))
    );
}

#[hegel::test]
fn a_scenes_peak_is_from_sdr_white_to_pqs_and_as_said_over_sdr_white(tc: TestCase) {
    let nits = tc.draw(gs::floats::<f32>());
    let said = nits > 0.0 && nits <= PQ_PEAK_NITS;
    assert_eq!(scene_peak(nits).is_some(), said, "{nits}");
    if let Some(peak) = scene_peak(nits) {
        assert!((REFERENCE_WHITE_NITS..=PQ_PEAK_NITS).contains(&peak));
        assert!(
            peak == nits || nits < REFERENCE_WHITE_NITS,
            "{nits} as {peak}"
        );
    }
}

#[hegel::test]
fn the_lower_of_two_peaks_is_neither_ones_and_either_way_round(tc: TestCase) {
    let peak = |tc: &TestCase| {
        tc.draw(gs::booleans())
            .then(|| tc.draw(gs::floats::<f32>().min_value(0.0).max_value(PQ_PEAK_NITS)))
    };
    let (a, b) = (peak(&tc), peak(&tc));
    assert_eq!(lower(a, b), lower(b, a));
    assert_eq!(lower(a, b).is_some(), a.is_some() || b.is_some());
    for said in [a, b].into_iter().flatten() {
        assert!(lower(a, b).unwrap() <= said);
    }
    assert!([a, b].contains(&lower(a, b)));
}
