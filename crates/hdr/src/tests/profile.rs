use super::*;
use crate::{CmVersion, fit};

fn close(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance
}

#[test]
fn each_curve_is_named_by_its_key_in_settings_too() {
    for curve in ToneCurve::ALL {
        assert_eq!(ToneCurve::from_key(curve.key()), Some(curve));
        let json = serde_json::to_string(&curve).unwrap();
        assert_eq!(json, format!("\"{}\"", curve.key()));
        assert_eq!(serde_json::from_str::<ToneCurve>(&json).unwrap(), curve);
    }
    assert_eq!(ToneCurve::from_key("plays"), None);
    assert_eq!(ToneCurve::default(), ToneCurve::Bt2390);
}

#[test]
fn next_goes_through_every_curve_and_back() {
    let mut curve = ToneCurve::Bt2390;
    let mut seen = Vec::new();
    for _ in ToneCurve::ALL {
        seen.push(curve);
        curve = curve.next();
    }
    assert_eq!(seen, ToneCurve::ALL);
    assert_eq!(curve, ToneCurve::Bt2390);
}

#[test]
fn a_video_follows_its_own_curves_then_bt2390_at_first() {
    assert_eq!(
        ToneMapping::default(),
        ToneMapping {
            own: true,
            curve: ToneCurve::Bt2390
        }
    );
}

/// Light relative to SDR white (203 nits) by `curve` under `headroom`, for
/// a video whose peak is `peak` nits where known.
fn light(curve: ToneCurve, x: f32, headroom: f32, peak: Option<f32>) -> f32 {
    match curve.fitted(headroom, peak) {
        Fit::Reinhard(knee) => {
            let peak = peak.map(|nits| nits / REFERENCE_WHITE_NITS);
            crate::reinhard(x, knee, headroom, peak)
        }
        Fit::Bt2390(fit) => fit.light(x),
        Fit::Shot(fit) => fit.light(x),
    }
}

#[test]
fn bt2390_reaches_the_screens_peak_at_the_videos() {
    for (peak, headroom) in [(1000.0, 1.0), (4000.0, 1.0), (1000.0, 2.5), (10000.0, 4.0)] {
        let at_peak = light(
            ToneCurve::Bt2390,
            peak / REFERENCE_WHITE_NITS,
            headroom,
            Some(peak),
        );
        // Black's raised a little, which lifts the rest a hair.
        assert!(
            close(at_peak, headroom, 3e-3 * headroom),
            "{peak} under {headroom}: {at_peak}"
        );
        let past = light(
            ToneCurve::Bt2390,
            2.0 * peak / REFERENCE_WHITE_NITS,
            headroom,
            Some(peak),
        );
        assert!(
            close(past, headroom, 3e-3 * headroom),
            "past {peak}: {past}"
        );
    }
}

#[test]
fn bt2390_leaves_alone_what_fits_and_dim_light_but_black() {
    // A 1,000-nit video on a screen of 1,015 nits, black's lift aside.
    for nits in [50.0, 203.0, 600.0, 1000.0] {
        let x = nits / REFERENCE_WHITE_NITS;
        let fitted = light(ToneCurve::Bt2390, x, 5.0, Some(1000.0));
        assert!(close(fitted, x, 1e-2 * x), "{nits}: {fitted}");
    }
    // Under its knee on an SDR screen.
    let fitted = light(ToneCurve::Bt2390, 0.25, 1.0, Some(1000.0));
    assert!(close(fitted, 0.25, 1e-2 * 0.25), "{fitted}");
    // Black's raised to the screen's, a 200th of a nit, which lifts the
    // darkest light.
    let black = light(ToneCurve::Bt2390, 0.0, 1.0, Some(1000.0)) * REFERENCE_WHITE_NITS;
    assert!(close(black, 0.005, 1e-4), "{black}");
    let dim = light(
        ToneCurve::Bt2390,
        1.0 / REFERENCE_WHITE_NITS,
        1.0,
        Some(1000.0),
    );
    assert!(dim > 1.0 / REFERENCE_WHITE_NITS, "{dim}");
}

/// On an SDR screen, SDR white is a third of the way along BT.2390's
/// spline, where a light six millionths brighter is fitted brighter too.
/// PQ's coding of the two was off by more than they differ.
#[test]
fn bt2390_on_an_sdr_screen_fits_a_light_over_white_above_it() {
    let [white, brighter] = [1.0, 1.000_006_2].map(|x| light(ToneCurve::Bt2390, x, 1.0, None));
    assert!(white < brighter, "{white} then {brighter}");
}

#[test]
fn an_unknown_peak_is_taken_as_1000_nits() {
    for curve in [ToneCurve::Bt2390, ToneCurve::DolbyStatic] {
        assert_eq!(
            curve.params(1.0, None),
            curve.params(1.0, Some(UNKNOWN_PEAK_NITS))
        );
    }
}

#[test]
fn dolby_static_takes_the_screens_middle_and_the_videos_peak_to_its_own() {
    for (curve, white) in [
        (ToneCurve::DolbyStatic, GRADED_WHITE_NITS),
        (ToneCurve::DolbyStatic203, REFERENCE_WHITE_NITS),
    ] {
        for headroom in [1.0, 3.0] {
            let peak = 4000.0;
            let Fit::Shot(fitted) = curve.fitted(headroom, Some(peak)) else {
                panic!("{curve:?} isn't ST 2094-10's");
            };
            assert_eq!(fitted.white, white);
            let display = white * headroom;
            let middle = (nits_to_pq(0.005) + nits_to_pq(display)) / 2.0;
            assert!(close(fitted.signal(middle), middle, 1e-4), "{curve:?}");
            let top = light(curve, peak / REFERENCE_WHITE_NITS, headroom, Some(peak));
            assert!(close(top, headroom, 1e-3 * headroom), "{curve:?}: {top}");
        }
    }
}

#[test]
fn dolby_static_at_100_nits_is_brighter_than_at_203() {
    for nits in [5.0, 50.0, 203.0, 500.0] {
        let x = nits / REFERENCE_WHITE_NITS;
        let at_100 = light(ToneCurve::DolbyStatic, x, 1.0, Some(1000.0));
        let at_203 = light(ToneCurve::DolbyStatic203, x, 1.0, Some(1000.0));
        assert!(at_100 > at_203, "{nits}: {at_100} against {at_203}");
    }
}

#[test]
fn reinhards_knee_leaves_light_alone_up_to_half_the_headroom() {
    let curve = ToneCurve::Reinhard;
    assert_eq!(curve.fitted(2.0, None), Fit::Reinhard(0.5));
    assert_eq!(light(curve, KNEE * 2.0, 2.0, Some(1000.0)), KNEE * 2.0);
    assert!(light(curve, KNEE * 2.0 + 0.1, 2.0, Some(1000.0)) < KNEE * 2.0 + 0.1);
}

/// The shaders tell the curves apart by the first float.
#[test]
fn params_say_which_curve_they_are() {
    let first = |curve: ToneCurve| curve.params(2.0, Some(1000.0))[0];
    assert_eq!(first(ToneCurve::Reinhard), 1.0);
    assert_eq!(first(ToneCurve::Bt2390), 2.0);
    assert_eq!(first(ToneCurve::DolbyStatic), 3.0);
    assert_eq!(first(ToneCurve::DolbyStatic203), 3.0);
    assert_eq!(ToneCurve::Reinhard.params(2.0, None)[1], KNEE);
    let Fit::Bt2390(bt2390) = ToneCurve::Bt2390.fitted(2.0, Some(1000.0)) else {
        panic!("not BT.2390's");
    };
    let params = ToneCurve::Bt2390.params(2.0, Some(1000.0));
    assert_eq!(params[1..6], bt2390.params());
    assert_eq!(params[5], REFERENCE_WHITE_NITS);
    // ST 2094-10's as a shot's, and its white after the screen's peak.
    let params = ToneCurve::DolbyStatic203.params(2.0, Some(1000.0));
    assert_eq!(params[14], REFERENCE_WHITE_NITS);
    assert!(
        close(params[13], 2.0, 1e-3),
        "the screen's peak: {}",
        params[13]
    );
}

#[test]
fn a_shots_own_curve_is_for_dolbys_100_nit_white() {
    let shot = [0.1, 0.4, 0.75];
    let fitted = fit(CmVersion::V2_9, shot, 0.75, &[], 100.0);
    assert_eq!(fitted.white, GRADED_WHITE_NITS);
    assert_eq!(fitted.params()[14], GRADED_WHITE_NITS);
    assert_eq!(fitted.params()[0], 1.0);
}

#[test]
fn a_table_looks_up_what_its_curve_works_out() {
    let fit = ToneCurve::Bt2390.fitted(1.0, Some(4000.0));
    let Fit::Bt2390(curve) = fit else {
        panic!("not BT.2390's");
    };
    let table = LightTable::new(|light| curve.light(light));
    for nits in [0.01, 1.0, 100.0, 203.0, 1000.0, 4000.0, 9000.0] {
        let x = nits / REFERENCE_WHITE_NITS;
        let (looked_up, worked_out) = (table.tone(x), curve.light(x));
        assert!(
            close(looked_up, worked_out, 1e-4 * worked_out.max(1e-3)),
            "{nits}: {looked_up} against {worked_out}"
        );
    }
}
