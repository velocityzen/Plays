use ffmpeg_next::frame;
use ffmpeg_next::util::color::TransferCharacteristic;
use ffmpeg_next::util::format::Pixel;

use super::*;
use crate::testing::{attach_hdr10_plus, side_data_size};

fn close(a: f32, b: f32, tolerance: f32) -> bool {
    (a - b).abs() <= tolerance
}

fn pq_frame() -> frame::Video {
    let mut frame = frame::Video::new(Pixel::YUV420P10LE, 2, 2);
    frame.set_color_transfer_characteristic(TransferCharacteristic::SMPTE2084);
    frame
}

/// A curve as `ignore/DVprofile10.mkv`'s HDR10+ gives it: made for 500
/// nits, for a scene of 5,638.
fn sample() -> SceneCurve {
    let anchors = [172, 372, 552, 727, 815, 842, 872, 906, 935].map(|a| a as f32 / 1023.0);
    SceneCurve::new(500.0, 5638.2, [40.0 / 4095.0, 76.0 / 4095.0], &anchors).unwrap()
}

#[test]
fn a_curve_put_on_a_frame_is_as_big_as_ffmpegs_hdr10_plus() {
    let mut frame = pq_frame();
    assert!(sample().attach(&mut frame));
    let mut made = pq_frame();
    assert!(ffmpeg_safe::add_hdr_plus(&mut made).is_some());
    let kind = ffi::AVFrameSideDataType::AV_FRAME_DATA_DYNAMIC_HDR_PLUS;
    assert_eq!(side_data_size(&frame, kind), side_data_size(&made, kind));
}

#[test]
fn a_frame_gives_back_the_curve_put_on_it() {
    let curve = sample();
    let mut frame = pq_frame();
    assert!(curve.attach(&mut frame));
    let read = SceneCurve::of(&frame).unwrap();
    assert!(close(read.target, curve.target, 0.5));
    assert!(close(read.peak, curve.peak, 0.1), "{}", read.peak);
    assert_eq!(read.count, curve.count);
    for (a, b) in read.knee.iter().zip(&curve.knee) {
        assert!(close(*a, *b, 0.5 / 4095.0));
    }
    for (a, b) in read.anchors().iter().zip(curve.anchors()) {
        assert!(close(*a, *b, 0.5 / 1023.0));
    }
    // Its peak is the frame's scene's.
    assert_eq!(Some(read.peak), crate::hdr10_plus_peak(&frame));
}

#[test]
fn a_frame_without_a_curve_gives_none() {
    let mut frame = pq_frame();
    assert_eq!(SceneCurve::of(&frame), None);
    // HDR10+ of the scene's peak alone, its tone mapping flag off.
    attach_hdr10_plus(&mut frame, [12_000, 15_000, 3_000]);
    assert_eq!(SceneCurve::of(&frame), None);
}

#[test]
fn a_curve_needs_anchors_a_knee_under_the_peak_and_peaks() {
    let knee = [0.1, 0.2];
    assert!(SceneCurve::new(500.0, 4000.0, knee, &[0.5]).is_some());
    assert_eq!(SceneCurve::new(500.0, 4000.0, knee, &[]), None);
    assert_eq!(SceneCurve::new(500.0, 4000.0, knee, &[0.5; 16]), None);
    assert_eq!(SceneCurve::new(500.0, 4000.0, [1.0, 0.2], &[0.5]), None);
    assert_eq!(SceneCurve::new(0.0, 4000.0, knee, &[0.5]), None);
    assert_eq!(SceneCurve::new(500.0, 0.0, knee, &[0.5]), None);
    assert_eq!(SceneCurve::new(f32::NAN, 4000.0, knee, &[0.5]), None);
    assert_eq!(SceneCurve::new(500.0, 4000.0, knee, &[f32::INFINITY]), None);
    // The rest is clamped: a target over the scene's peak is the peak.
    let clamped = SceneCurve::new(9000.0, 4000.0, [-0.5, 2.0], &[1.5, -1.0]).unwrap();
    assert_eq!(clamped.target, 4000.0);
    assert_eq!(clamped.knee, [0.0, 0.0], "a knee at black");
    assert_eq!(clamped.anchors(), [1.0, 0.0]);
    let clamped = SceneCurve::new(500.0, 4000.0, [0.2, 2.0], &[0.5]).unwrap();
    assert_eq!(clamped.knee, [0.2, 1.0]);
    let near_black = SceneCurve::new(500.0, 4000.0, [1e-5, 0.5], &[0.5]).unwrap();
    assert_eq!(near_black.knee, [0.0, 0.0]);
}

#[test]
fn a_scene_under_the_screens_peak_is_shown_as_it_is() {
    let curve = sample();
    assert_eq!(curve.fitted(curve.peak), None);
    assert_eq!(curve.fitted(10_000.0), None);
    assert!(curve.fitted(curve.peak - 1.0).is_some());
}

#[test]
fn on_its_own_display_the_curve_is_as_made() {
    let curve = sample();
    let fitted = curve.fitted(curve.target).unwrap();
    assert_eq!(fitted.knee, curve.knee);
    assert_eq!(fitted.degree, curve.count + 1);
    let points = &fitted.points[..=fitted.degree];
    assert_eq!(points[0], 0.0);
    assert_eq!(&points[1..fitted.degree], curve.anchors());
    assert_eq!(points[fitted.degree], 1.0);
    // Straight to the knee, then the Bézier curve, to the display's peak at
    // the scene's.
    assert!(close(
        fitted.at(curve.knee[0] / 2.0),
        curve.knee[1] / 2.0,
        1e-6
    ));
    assert!(close(fitted.at(curve.knee[0]), curve.knee[1], 1e-6));
    assert!(close(fitted.at(1.0), 1.0, 1e-6));
}

#[test]
fn a_quadratic_through_the_middle_is_a_straight_line() {
    let curve = SceneCurve::new(1000.0, 4000.0, [0.0, 0.0], &[0.5]).unwrap();
    let fitted = curve.fitted(1000.0).unwrap();
    for x in [0.0, 0.1, 0.37, 0.5, 0.9, 1.0] {
        assert!(close(fitted.at(x), x, 1e-6), "{x}");
    }
}

#[test]
fn a_screen_near_the_scenes_peak_shows_it_nearly_as_it_is() {
    let curve = sample();
    let display = curve.peak * 0.999;
    let fitted = curve.fitted(display).unwrap();
    for x in [0.001, 0.01, 0.1, 0.5, 0.9] {
        let nits = fitted.at(x) * display;
        assert!(
            close(nits, x * curve.peak, 0.01 * curve.peak),
            "{x}: {nits}"
        );
    }
}

#[test]
fn a_dimmer_screen_than_the_target_shows_the_scene_brighter_for_its_peak() {
    // Of its peak, as a dimmer screen needs to show as much.
    let curve = sample();
    let made = curve.fitted(curve.target).unwrap();
    let sdr = curve.fitted(REFERENCE_WHITE_NITS).unwrap();
    for x in [0.005, 0.02, 0.05, 0.2, 0.6] {
        assert!(sdr.at(x) > made.at(x), "{x}");
    }
}

#[test]
fn bezier_curves_meet_their_ends_and_take_their_points_weights() {
    let points = [0.0, 0.2, 0.9, 1.0];
    assert_eq!(bezier(&points, 0.0), 0.0);
    assert_eq!(bezier(&points, 1.0), 1.0);
    // A cubic's middle: (P0 + 3 P1 + 3 P2 + P3) / 8.
    assert!(close(bezier(&points, 0.5), (0.6 + 2.7 + 1.0) / 8.0, 1e-6));
    // Either side of it, worked out from either end.
    let t = 0.25;
    let by_hand = 3.0 * t * (1.0 - t) * (1.0 - t) * 0.2 + 3.0 * t * t * (1.0 - t) * 0.9 + t * t * t;
    assert!(close(bezier(&points, t), by_hand, 1e-6));
    let t = 0.75;
    let by_hand = 3.0 * t * (1.0 - t) * (1.0 - t) * 0.2 + 3.0 * t * t * (1.0 - t) * 0.9 + t * t * t;
    assert!(close(bezier(&points, t), by_hand, 1e-6));
}

#[test]
fn a_curves_table_follows_it_under_the_headroom() {
    let curve = sample();
    let headroom = 2.0;
    let table = CurveTable::new(&curve, headroom).unwrap();
    let fitted = curve.fitted(headroom * REFERENCE_WHITE_NITS).unwrap();
    let peak = curve.peak / REFERENCE_WHITE_NITS;
    for i in 0..=10_000 {
        // More of them in the darks.
        let light = peak * (i as f32 / 10_000.0).powi(3);
        let looked_up = table.tone(light);
        let worked_out = fitted.at(light / peak) * headroom;
        let tolerance = 1e-6 + 1e-4 * worked_out;
        assert!(
            close(looked_up, worked_out, tolerance),
            "{light}: {looked_up}, not {worked_out}"
        );
    }
    assert!(close(table.tone(peak), headroom, 1e-6));
    assert_eq!(table.tone(peak * 3.0), headroom, "past the scene's peak");
    assert_eq!(table.tone(0.0), 0.0);
    // None for a scene that fits.
    assert_eq!(
        CurveTable::new(&curve, curve.peak / REFERENCE_WHITE_NITS),
        None
    );
}

/// Where a curve bends sharply from black, the table's straight steps are
/// off it by more than a real scene's are, but no more than its bend lets
/// them be. A real scene's bend adds a fifth of a millionth at most, and a
/// straight line's none.
#[test]
fn a_curves_table_is_off_it_by_no_more_than_its_bend_lets_steps_be() {
    // 12th degree, its second point at 1, made for a 1-nit display.
    let mut anchors = [0.0; 11];
    anchors[1] = 1.0;
    let curve = SceneCurve::new(1.0, 1916.0, [0.0, 0.0], &anchors).unwrap();
    let headroom = 3.0;
    let table = CurveTable::new(&curve, headroom).unwrap();
    let fitted = curve.fitted(headroom * REFERENCE_WHITE_NITS).unwrap();
    let light = 0.03125;
    let worked_out = fitted.at(light * REFERENCE_WHITE_NITS / curve.peak) * headroom;
    let off = (table.tone(light) - worked_out).abs();
    let slack = 1e-6 + 1e-4 * worked_out;
    assert!(off > slack, "{off}");
    assert!(off <= slack + fitted.table_off_by(headroom), "{off}");

    let curve = sample();
    for headroom in [1.0, 2.0] {
        let fitted = curve.fitted(headroom * REFERENCE_WHITE_NITS).unwrap();
        let bend = fitted.table_off_by(headroom);
        assert!(bend < 2e-7, "under {headroom}: {bend}");
    }
    let straight = SceneCurve::new(1000.0, 4000.0, [0.0, 0.0], &[0.5]).unwrap();
    assert_eq!(straight.fitted(1000.0).unwrap().table_off_by(1.0), 0.0);
}

#[test]
fn the_shaders_get_a_fitted_curves_degree_peak_knee_and_points_after_black() {
    let curve = sample();
    let fitted = curve.fitted(REFERENCE_WHITE_NITS).unwrap();
    let params = curve.params(REFERENCE_WHITE_NITS);
    let degree = fitted.degree;
    assert_eq!(params[0], degree as f32);
    assert!(
        close(params[1], 5638.0 / REFERENCE_WHITE_NITS, 0.01),
        "{}",
        params[1]
    );
    assert_eq!(params[2..4], fitted.knee);
    assert_eq!(params[4..4 + degree], fitted.points[1..=degree]);
    assert_eq!(params[3 + degree], 1.0, "the last point");
    assert!(params[4 + degree..].iter().all(|&rest| rest == 0.0));
    // A scene under the screen's peak: none, as the shaders take it.
    assert_eq!(curve.params(6000.0), [0.0; SCENE_PARAMS]);
}
