use ffmpeg_next::frame;
use ffmpeg_next::util::color::TransferCharacteristic;
use ffmpeg_next::util::format::Pixel;
use hegel::TestCase;
use hegel::generators as gs;

use super::*;

fn code(tc: &TestCase) -> u16 {
    tc.draw(gs::integers::<u16>().min_value(0).max_value(4095))
}

fn unit(tc: &TestCase) -> f32 {
    tc.draw(gs::floats::<f32>().min_value(0.0).max_value(1.0))
}

/// Any curve an RPU could give, its trims for up to more displays than
/// a curve keeps.
fn curve(tc: &TestCase) -> ShotCurve {
    let count = tc.draw(
        gs::integers::<usize>()
            .min_value(0)
            .max_value(MOST_TRIMS + 2),
    );
    let trims: Vec<Trim> = (0..count)
        .map(|_| Trim {
            target: code(tc),
            codes: std::array::from_fn(|_| code(tc)),
        })
        .collect();
    ShotCurve::new(
        std::array::from_fn(|_| code(tc)),
        std::array::from_fn(|_| code(tc)),
        code(tc),
        &trims,
    )
}

/// A screen's peak, in nits: from a dim one to PQ's peak.
fn display(tc: &TestCase) -> f32 {
    tc.draw(
        gs::floats::<f32>()
            .min_value(1.0)
            .max_value(crate::PQ_PEAK_NITS),
    )
}

#[hegel::test]
fn a_fitted_curve_keeps_light_in_order(tc: TestCase) {
    let fitted = curve(&tc).fitted(display(&tc));
    let mut xs = [unit(&tc), unit(&tc)];
    xs.sort_by(f32::total_cmp);
    let [darker, brighter] = xs.map(|x| fitted.signal(x));
    assert!(darker <= brighter + 1e-6, "{xs:?}: {darker} > {brighter}");
}

#[hegel::test]
fn a_fitted_curve_stays_between_the_screens_black_and_peak(tc: TestCase) {
    let fitted = curve(&tc).fitted(display(&tc));
    let [black, peak] = fitted.target;
    let y = fitted.signal(unit(&tc));
    assert!(
        (black - 1e-6..=peak + 1e-6).contains(&y),
        "{y} of {fitted:?}"
    );
    assert!(
        fitted.light(tc.draw(gs::floats::<f32>().min_value(0.0).max_value(50.0)))
            <= fitted.peak_light * (1.0 + 1e-4)
    );
}

#[hegel::test]
fn untrimmed_the_curve_takes_the_shots_darkest_to_its_first_anchor(tc: TestCase) {
    let shot: [f32; 3] = std::array::from_fn(|_| unit(&tc));
    let fitted = fit(shot, 1.0, &[], display(&tc));
    let [low, high] = fitted.source;
    assert!(high > low);
    let [black, peak] = fitted.target;
    let first = fitted.coefficients[0];
    assert!((black..=peak).contains(&first));
    assert!((fitted.signal(low) - first).abs() <= 1e-6);
}

#[hegel::test]
fn on_a_trims_own_display_the_trims_are_its_own(tc: TestCase) {
    let curve = curve(&tc);
    tc.assume(!curve.trims().is_empty());
    let index = tc.draw(
        gs::integers::<usize>()
            .min_value(0)
            .max_value(curve.trims().len() - 1),
    );
    let values = curve.trims()[index].values();
    // A display whose PQ signal is the trims' own.
    let nits = crate::pq_to_nits(values[0]);
    tc.assume(nits >= 1.0);
    let fitted = curve.fitted(nits);
    for (got, want) in fitted.trims.iter().zip(&values[1..]) {
        assert!(
            (got - want).abs() <= 2e-3,
            "{:?} for {values:?}",
            fitted.trims
        );
    }
}

#[hegel::test]
fn a_frame_gives_back_any_curve_put_on_it(tc: TestCase) {
    let curve = curve(&tc);
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, 2, 2);
    frame.set_color_transfer_characteristic(TransferCharacteristic::SMPTE2084);
    assert!(curve.attach(&mut frame));
    assert_eq!(ShotCurve::of(&frame), Some(curve));
}

#[hegel::test]
fn saturation_never_passes_the_peak_nor_touches_gray(tc: TestCase) {
    let chroma = tc.draw(gs::floats::<f32>().min_value(-0.5).max_value(0.5));
    let gain = tc.draw(gs::floats::<f32>().min_value(-0.5).max_value(0.5));
    let peak = tc.draw(gs::floats::<f32>().min_value(1.0).max_value(16.0));
    let rgb: [f32; 3] = std::array::from_fn(|_| unit(&tc) * peak);
    for c in saturated(rgb, chroma, gain, peak) {
        assert!(c <= peak && c.is_finite(), "{rgb:?}: {c}");
    }
    let gray = unit(&tc) * peak;
    tc.assume(gray > 1e-3);
    let factor = (1.0 + chroma).powf(gain);
    for c in saturated([gray; 3], chroma, gain, peak) {
        assert!(
            (c - (gray * factor).min(peak)).abs() <= 1e-4 * peak,
            "{gray}: {c}"
        );
    }
}
