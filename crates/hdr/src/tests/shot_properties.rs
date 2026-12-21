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
    curve_after(tc, &[])
}

/// Any curve an RPU could give whose trims start with `first`, then any
/// for up to more displays than a curve keeps.
fn curve_after(tc: &TestCase, first: &[Trim]) -> ShotCurve {
    let count = tc.draw(
        gs::integers::<usize>()
            .min_value(0)
            .max_value(MOST_TRIMS + 2),
    );
    let trims: Vec<Trim> = first
        .iter()
        .copied()
        .chain((0..count).map(|_| trim(tc, 0)))
        .collect();
    ShotCurve::new(
        std::array::from_fn(|_| code(tc)),
        std::array::from_fn(|_| code(tc)),
        code(tc),
        &trims,
    )
    .for_version(version(tc))
}

fn version(tc: &TestCase) -> CmVersion {
    if tc.draw(gs::booleans()) {
        CmVersion::V4_0
    } else {
        CmVersion::V2_9
    }
}

/// Any trim, for a display whose peak is `least` or brighter, of any
/// black, its primaries any of those known or unsaid.
fn trim(tc: &TestCase, least: u16) -> Trim {
    Trim {
        target: tc.draw(gs::integers::<u16>().min_value(least).max_value(4095)),
        codes: std::array::from_fn(|_| code(tc)),
        mid_contrast: code(tc),
        vectors: std::array::from_fn(|_| std::array::from_fn(|_| tc.draw(gs::integers::<u8>()))),
        tone_detail: code(tc),
        black: code(tc),
        primaries: primaries(tc),
    }
}

/// Any of the primaries known, or none.
fn primaries(tc: &TestCase) -> Option<Primaries> {
    Primaries::of_index(tc.draw(gs::integers::<u8>().max_value(3)))
}

/// A screen's peak, in nits: from none, as dim as one may say, to PQ's
/// peak.
fn display(tc: &TestCase) -> f32 {
    tc.draw(
        gs::floats::<f32>()
            .min_value(0.0)
            .max_value(crate::PQ_PEAK_NITS),
    )
}

/// PQ's `signal` as nits, in f64 (SMPTE ST 2084).
fn pq_nits(signal: f64) -> f64 {
    let (m1, m2) = (2610.0 / 16384.0, 2523.0 / 4096.0 * 128.0);
    let (c1, c2, c3) = (
        3424.0 / 4096.0,
        2413.0 / 4096.0 * 32.0,
        2392.0 / 4096.0 * 32.0,
    );
    let p = signal.powf(1.0 / m2);
    10_000.0 * ((p - c1).max(0.0) / (c2 - c3 * p)).powf(1.0 / m1)
}

#[hegel::test]
fn a_fitted_curve_keeps_light_in_order(tc: TestCase) {
    let fitted = curve(&tc).fitted(display(&tc), Primaries::Bt709);
    let mut xs = [unit(&tc), unit(&tc)];
    xs.sort_by(f32::total_cmp);
    let [darker, brighter] = xs.map(|x| fitted.signal(x));
    assert!(darker <= brighter + 1e-6, "{xs:?}: {darker} > {brighter}");
}

#[hegel::test]
fn a_fitted_curve_stays_between_the_screens_black_and_peak(tc: TestCase) {
    let fitted = curve(&tc).fitted(display(&tc), Primaries::Bt709);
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
    let fitted = fit(version(&tc), shot, 1.0, &[], display(&tc));
    let [low, high] = fitted.shape.ends();
    assert!(high > low);
    let [black, peak] = fitted.target;
    let first = match fitted.shape {
        ShotShape::Rational { coefficients, .. } => coefficients[0],
        ShotShape::Spline { target, .. } => target[0],
    };
    assert!((black..=peak).contains(&first), "{fitted:?}");
    assert!((fitted.signal(low) - first).abs() <= 1e-6);
}

#[hegel::test]
fn cm_v4s_anchors_and_slopes_climb_within_the_screen(tc: TestCase) {
    let shot: [f32; 3] = std::array::from_fn(|_| unit(&tc));
    let trims = [Trim {
        mid_contrast: code(&tc),
        ..trim(&tc, 0)
    }
    .values()];
    let fitted = fit(CmVersion::V4_0, shot, unit(&tc), &trims, display(&tc));
    let ShotShape::Spline {
        source: [x1, x2, x3],
        target: [y1, y2, y3],
        slopes,
    } = fitted.shape
    else {
        panic!("{fitted:?} isn't CM v4's");
    };
    let [black, peak] = fitted.target;
    assert!(x1 < x2 && x2 < x3, "{fitted:?}");
    assert!(
        black <= y1 && y1 <= y2 && y2 <= y3 && y3 <= peak,
        "{fitted:?}"
    );
    // Each slope within three times the rise over the run beside it,
    // which keeps Hermite's cubic climbing: worked out in f64, so within
    // what rounding the anchors to f32 moves that bound, a rise of two
    // f32 steps at either end over the run.
    let [s1, s2, s3] = slopes;
    let step = |a: f32| a.abs().next_up() - a.abs();
    let rounding = |a: f32, b: f32, run: f32| 3.0 * 2.0 * (step(a) + step(b)) / run;
    let below = 3.0 * (y2 - y1) / (x2 - x1);
    let above = 3.0 * (y3 - y2) / (x3 - x2);
    let below_slack = rounding(y1, y2, x2 - x1) + below * rounding(x1, x2, x2 - x1) / 3.0;
    let above_slack = rounding(y2, y3, x3 - x2) + above * rounding(x2, x3, x3 - x2) / 3.0;
    let within =
        |s: f32, most: f32, slack: f32| (0.0..=most * (1.0 + 1e-5) + 1e-6 + slack).contains(&s);
    assert!(
        within(s1, below, below_slack)
            && within(s2, below.min(above), below_slack.max(above_slack))
            && within(s3, above, above_slack),
        "{fitted:?}"
    );
}

#[hegel::test]
fn more_mid_contrast_never_flattens_cm_v4s_curve_at_the_average(tc: TestCase) {
    let shot: [f32; 3] = std::array::from_fn(|_| unit(&tc));
    let display = display(&tc);
    let mut codes = [code(&tc), code(&tc)];
    codes.sort_unstable();
    let [less, more] = codes.map(|code| {
        let trims = [Trim {
            mid_contrast: code,
            ..Trim::new(4095, [2048; 5])
        }
        .values()];
        match fit(CmVersion::V4_0, shot, 1.0, &trims, display).shape {
            ShotShape::Spline { slopes, .. } => slopes[1],
            shape => panic!("{shape:?} isn't CM v4's"),
        }
    });
    assert!(less <= more, "{codes:?}: {less} > {more}");
}

#[hegel::test]
fn on_a_trims_own_display_the_trims_are_its_own(tc: TestCase) {
    // The dimmest display of a nit or more, so one of those always has
    // trims, where assuming a curve had them rejected too many.
    let lit = (0..=4095)
        .find(|&code| crate::pq_to_nits(f32::from(code) / 4095.0) >= 1.0)
        .unwrap();
    let curve = curve_after(&tc, &[trim(&tc, lit)]);
    // Of trims for displays of one peak, the screen's primaries pick one.
    let lit: Vec<Trim> = curve
        .trims_for(Primaries::Bt709)
        .into_iter()
        .filter(|trim| trim.target >= lit)
        .collect();
    let index = tc.draw(
        gs::integers::<usize>()
            .min_value(0)
            .max_value(lit.len() - 1),
    );
    let values = lit[index].values();
    // A display whose PQ signal is the trims' own, its nits worked out in
    // f64: only their rounding to f32 moves the signal, by about 1e-8,
    // which leaves the trims their own well within 1e-4.
    let nits = pq_nits(f64::from(values[0])) as f32;
    let fitted = curve.fitted(nits, Primaries::Bt709);
    for (got, want) in fitted.trims.iter().zip(&values[1..]) {
        assert!(
            (got - want).abs() <= 1e-4,
            "{:?} for {values:?}",
            fitted.trims
        );
    }
}

/// Any shot's level 1 in order whose brightest is 100 nits or more.
fn kept_level1(tc: &TestCase) -> [u16; 3] {
    let codes = |least: u16, most: u16| gs::integers::<u16>().min_value(least).max_value(most);
    let brightest = tc.draw(codes(2081, 4095));
    let average = tc.draw(codes(0, brightest));
    [tc.draw(codes(0, average)), average, brightest]
}

/// Any curve put on a frame comes back from it, but six-vector trims all
/// 0, which FFmpeg can't tell from a block too short to have them, so
/// they come back as none.
#[hegel::test]
fn a_frame_gives_back_any_curve_put_on_it(tc: TestCase) {
    let curve = ShotCurve {
        level1: kept_level1(&tc),
        ..curve(&tc)
    };
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, 2, 2);
    frame.set_color_transfer_characteristic(TransferCharacteristic::SMPTE2084);
    assert!(curve.attach(&mut frame));
    let read: Vec<Trim> = (curve.trims().iter())
        .map(|&trim| Trim {
            vectors: trim
                .vectors
                .map(|codes| if codes == [0; 6] { [128; 6] } else { codes }),
            ..trim
        })
        .collect();
    let read = ShotCurve::new(curve.level1, curve.level3, curve.mastered, &read)
        .for_version(curve.version);
    assert_eq!(ShotCurve::of(&frame), Some(read));
}

#[hegel::test]
fn six_vector_trims_never_pass_the_peak_and_none_leave_light_be(tc: TestCase) {
    let peak = tc.draw(gs::floats::<f32>().min_value(1.0).max_value(16.0));
    let rgb: [f32; 3] = std::array::from_fn(|_| unit(&tc) * peak);
    let vectors = Trim {
        vectors: std::array::from_fn(|_| std::array::from_fn(|_| tc.draw(gs::integers::<u8>()))),
        ..Trim::new(2081, [2048; 5])
    }
    .values();
    let vectors = [7, 13].map(|from| std::array::from_fn(|i| vectors[from + i]));
    let white = tc.draw(gs::floats::<f32>().min_value(48.0).max_value(1000.0));
    for c in six_vectored(rgb, vectors, white, peak) {
        assert!(c <= peak && c.is_finite(), "{rgb:?}: {c}");
    }
    assert_eq!(six_vectored(rgb, [[0.0; 6]; 2], white, peak), rgb);
}

#[hegel::test]
fn saturation_never_passes_the_peak_nor_touches_gray(tc: TestCase) {
    let chroma = tc.draw(gs::floats::<f32>().min_value(-0.5).max_value(0.5));
    let gain = tc.draw(gs::floats::<f32>().min_value(-0.5).max_value(0.5));
    let peak = tc.draw(gs::floats::<f32>().min_value(1.0).max_value(16.0));
    // Channels of any light, those out of BT.709's colors below none.
    let rgb: [f32; 3] =
        std::array::from_fn(|_| tc.draw(gs::floats::<f32>().min_value(-peak).max_value(peak)));
    for (c, was) in saturated(rgb, chroma, gain, peak).into_iter().zip(rgb) {
        assert!(c <= peak && c.is_finite(), "{rgb:?}: {c}");
        // A channel of no light is left as it is.
        if was <= 0.0 {
            assert_eq!(c.to_bits(), was.to_bits(), "{rgb:?}: {c}");
        }
    }
    let gray = unit(&tc) * peak;
    let factor = (1.0 + chroma).powf(gain);
    for c in saturated([gray; 3], chroma, gain, peak) {
        assert!(
            (c - (gray * factor).min(peak)).abs() <= 1e-4 * peak,
            "{gray}: {c}"
        );
    }
}

/// Any bars that leave a picture in frames of any size make an area that
/// is within its frames and comes back from a frame of that size; any that
/// leave none make none.
#[hegel::test]
fn an_active_area_is_within_its_frames_and_comes_back_from_one(tc: TestCase) {
    let size: [u32; 2] =
        std::array::from_fn(|_| tc.draw(gs::integers::<u32>().min_value(1).max_value(64)));
    let bars: [u16; 4] = std::array::from_fn(|_| tc.draw(gs::integers::<u16>().max_value(70)));
    let [left, right, top, bottom] = bars.map(u32::from);
    let leaves_some = left + right < size[0] && top + bottom < size[1];
    let Some(active) = ActiveArea::new(bars, size) else {
        assert!(bars == [0; 4] || !leaves_some, "{bars:?} in {size:?}");
        return;
    };
    assert!(leaves_some && bars != [0; 4]);
    let [x0, y0, x1, y1] = active.edges();
    assert!(0.0 <= x0 && x0 < x1 && x1 <= 1.0, "{:?}", active.edges());
    assert!(0.0 <= y0 && y0 < y1 && y1 <= 1.0, "{:?}", active.edges());
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, size[0], size[1]);
    frame.set_color_transfer_characteristic(TransferCharacteristic::SMPTE2084);
    let curve = ShotCurve {
        level1: kept_level1(&tc),
        ..curve(&tc)
    }
    .filling(Some(active));
    assert!(curve.attach(&mut frame));
    let read = ShotCurve::of(&frame).and_then(|curve| curve.active);
    assert_eq!(read, Some(active));
}
