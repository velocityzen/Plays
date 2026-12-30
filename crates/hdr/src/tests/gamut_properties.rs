use hegel::TestCase;
use hegel::generators as gs;

use super::tests::{ictcp, in_bt709, numbered};
use super::*;
use crate::GRADED_WHITE_NITS;

/// Any of the numbered primaries.
fn gamut(tc: &TestCase) -> Gamut {
    numbered(tc.draw(gs::integers::<u8>().max_value(8)))
}

/// Any screen's primaries.
fn screen(tc: &TestCase) -> Primaries {
    match tc.draw(gs::integers::<u8>().max_value(2)) {
        0 => Primaries::DisplayP3,
        1 => Primaries::Bt709,
        _ => Primaries::Bt2020,
    }
}

/// Any real color in `from`'s gamut, in linear BT.709 light relative to
/// Dolby's 100-nit white, no brighter than 4 times it: of no less than none
/// of each of BT.2100's LMS, as cameras' gamuts' primaries past the colors
/// we see have.
fn color_in(tc: &TestCase, from: Gamut) -> [f32; 3] {
    let channel = || tc.draw(gs::floats::<f32>().min_value(0.0).max_value(4.0));
    let rgb = in_bt709(from, [channel(), channel(), channel()]);
    tc.assume(by_rows(BT709_TO_LMS, rgb).iter().all(|&c| c >= 0.0));
    rgb
}

#[hegel::test]
fn a_squeeze_keeps_a_colors_intensity_and_hue_and_takes_chroma_from_it(tc: TestCase) {
    let (from, screen) = (gamut(&tc), screen(&tc));
    let Some(squeeze) = GamutSqueeze::new(from, screen) else {
        return;
    };
    let rgb = color_in(&tc, from);
    let squeezed = squeeze.squeezed(rgb, GRADED_WHITE_NITS);
    let [intensity, chroma, hue] = ictcp(rgb);
    let [now, less, turned] = ictcp(squeezed);
    assert!((now - intensity).abs() < 2e-4, "{rgb:?} to {squeezed:?}");
    assert!(less <= chroma + 2e-4, "{rgb:?} to {squeezed:?}");
    let turn = std::f32::consts::TAU;
    let apart = (turned - hue).rem_euclid(turn);
    // Hue means nothing at no chroma.
    if less > 1e-3 {
        assert!(apart.min(turn - apart) < 2e-3, "{rgb:?} to {squeezed:?}");
    }
}

#[hegel::test]
fn more_chroma_is_never_squeezed_to_less(tc: TestCase) {
    let (from, screen) = (gamut(&tc), screen(&tc));
    let Some(squeeze) = GamutSqueeze::new(from, screen) else {
        return;
    };
    let rgb = color_in(&tc, from);
    // The same color, less of its chroma, at its intensity: a mix of it
    // and the gray of its intensity in ICtCp.
    let share = tc.draw(gs::floats::<f32>().min_value(0.0).max_value(1.0));
    let lms = by_rows(BT709_TO_LMS, rgb.map(|c| c * GRADED_WHITE_NITS)).map(nits_to_pq);
    let [intensity, ct, cp] = by_rows(LMS_TO_ICTCP, lms);
    let nits = by_rows(ICTCP_TO_LMS, [intensity, ct * share, cp * share]).map(pq_to_nits);
    let paler = by_rows(LMS_TO_BT709, nits).map(|c| c / GRADED_WHITE_NITS);
    let [_, more, _] = ictcp(squeeze.squeezed(rgb, GRADED_WHITE_NITS));
    let [_, less, _] = ictcp(squeeze.squeezed(paler, GRADED_WHITE_NITS));
    assert!(
        less <= more + 2e-4,
        "{paler:?} to {less}, {rgb:?} to {more}"
    );
}

#[hegel::test]
fn a_color_of_the_mastering_displays_gamut_comes_into_the_screens(tc: TestCase) {
    let (from, screen) = (gamut(&tc), screen(&tc));
    let Some(squeeze) = GamutSqueeze::new(from, screen) else {
        return;
    };
    // Between black's PQ signal and a fifth's, the screen's edge is close
    // to gray, and the table's steps far apart for it.
    let rgb = color_in(&tc, from);
    let [intensity, _, _] = ictcp(rgb);
    tc.assume(intensity > 0.2);
    let squeezed = squeeze.squeezed(rgb, GRADED_WHITE_NITS);
    let screens = by_rows(squeeze.to_screen, squeezed);
    let brightest = screens[0].max(screens[1]).max(screens[2]);
    let dimmest = screens[0].min(screens[1]).min(screens[2]);
    assert!(dimmest >= -0.03 * brightest, "{rgb:?} to {screens:?}");
}

#[hegel::test]
fn a_protected_color_is_one_a_squeeze_leaves(tc: TestCase) {
    let from = gamut(&tc);
    let Some(squeeze) = GamutSqueeze::new(from, Primaries::Bt709) else {
        return;
    };
    // A color whose dimmest channel has at least the protected share of
    // its brightest: the first channel's the brightest, the others any.
    let protected = squeeze.protected_under(GRADED_WHITE_NITS);
    let brightest = tc.draw(gs::floats::<f32>().min_value(0.0).max_value(1.0));
    let channel = || {
        tc.draw(
            gs::floats::<f32>()
                .min_value(protected * brightest)
                .max_value(brightest),
        )
    };
    let rgb = [brightest, channel(), channel()];
    let squeezed = squeeze.squeezed(rgb, GRADED_WHITE_NITS);
    for (squeezed, c) in squeezed.iter().zip(rgb) {
        assert!((squeezed - c).abs() < 1e-3, "{rgb:?} to {squeezed}");
    }
}
