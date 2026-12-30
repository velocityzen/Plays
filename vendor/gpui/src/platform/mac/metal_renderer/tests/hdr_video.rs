//! Plays: 10-bit surfaces drawn by Metal, each a grey of known light, read
//! back as the screen shows it, against the light the hdr crate fits.

use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_video::buffer::{CVBufferSetAttachment, kCVAttachmentMode_ShouldPropagate};
use core_video::image_buffer::{
    kCVImageBufferColorPrimaries_ITU_R_2020, kCVImageBufferTransferFunction_ITU_R_709_2,
    kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ, kCVImageBufferYCbCrMatrix_ITU_R_2020,
    kCVImageBufferYCbCrMatrixKey,
};
use core_video::pixel_buffer::{
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey,
};
use hdr::{
    Fit, GRADED_WHITE_NITS, Gamut, Primaries, ShotCurve, ToneCurve, Trim, nits_to_pq, pq_to_nits,
    srgb_decode, srgb_encode,
};

use super::super::OffscreenSurfaces;
use super::*;
use crate::{Bounds, DevicePixels, Pixels, point, px, size};

/// Each surface's sides, in pixels.
const SIDE: usize = 16;

/// How a grey's samples code its light.
#[derive(Clone, Copy)]
enum Coded {
    /// PQ, SMPTE ST 2084.
    Pq,
    /// BT.709's, which is SDR.
    Sdr,
}

/// A grey as near `signal` (0 to 1) as 10 bits come, in `full` range or
/// video range, tagged BT.2020 and `coded`: the surface, and the signal
/// its samples hold.
fn grey(signal: f32, full: bool, coded: Coded) -> (CVPixelBuffer, f32) {
    let (format, code, held) = if full {
        let code = (signal * 1023.).round();
        let format = kCVPixelFormatType_420YpCbCr10BiPlanarFullRange;
        (format, code, code / 1023.)
    } else {
        let code = (64. + signal * 876.).round();
        let format = kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange;
        (format, code, (code - 64.) / 876.)
    };
    // Cb and Cr in the middle, so grey.
    (filled(format, code as u16, [512; 2], coded), held)
}

/// A surface of `format`, tagged BT.2020 and `coded`, its every pixel the
/// 10-bit codes `y` and `cb_cr`.
fn filled(format: u32, y: u16, cb_cr: [u16; 2], coded: Coded) -> CVPixelBuffer {
    let key = |key| unsafe { CFString::wrap_under_get_rule(key) };
    let none: CFDictionary<CFString, CFType> = CFDictionary::from_CFType_pairs(&[]);
    let options = CFDictionary::from_CFType_pairs(&[
        (
            key(unsafe { kCVPixelBufferIOSurfacePropertiesKey }),
            none.as_CFType(),
        ),
        (
            key(unsafe { kCVPixelBufferMetalCompatibilityKey }),
            CFBoolean::true_value().as_CFType(),
        ),
    ]);
    let buffer = CVPixelBuffer::new(format, SIDE, SIDE, Some(&options)).unwrap();
    assert_eq!(buffer.lock_base_address(0), 0);
    // Each 10-bit code in a 16-bit sample's top bits, Cb and Cr in turn.
    for (plane, values) in [(0, [y, y]), (1, cb_cr)] {
        let rows = buffer.get_height_of_plane(plane);
        let samples = buffer.get_bytes_per_row_of_plane(plane) * rows / 2;
        let samples = unsafe {
            let base = buffer.get_base_address_of_plane(plane) as *mut u16;
            std::slice::from_raw_parts_mut(base, samples)
        };
        for pair in samples.chunks_mut(2) {
            for (sample, value) in pair.iter_mut().zip(values) {
                *sample = value << 6;
            }
        }
    }
    buffer.unlock_base_address(0);
    let transfer = match coded {
        Coded::Pq => unsafe { kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ },
        Coded::Sdr => unsafe { kCVImageBufferTransferFunction_ITU_R_709_2 },
    };
    for (tag, value) in unsafe {
        [
            (
                kCVImageBufferYCbCrMatrixKey,
                kCVImageBufferYCbCrMatrix_ITU_R_2020,
            ),
            (
                kCVImageBufferColorPrimariesKey,
                kCVImageBufferColorPrimaries_ITU_R_2020,
            ),
            (kCVImageBufferTransferFunctionKey, transfer),
        ]
    } {
        attach(&buffer, tag, value as *const _);
    }
    buffer
}

/// A PQ surface in full range, its every pixel BT.2020's light of `nits`
/// in red, green and blue, as near as 10 bits come.
fn pq_color(nits: [f32; 3]) -> CVPixelBuffer {
    let (kr, kb) = (0.2627, 0.0593);
    let [r, g, b] = nits.map(nits_to_pq);
    let y = kr * r + (1. - kr - kb) * g + kb * b;
    let code = |signal: f32| (signal * 1023.).round() as u16;
    let chroma = |difference: f32, k: f32| code(difference / (2. * (1. - k)) + 512. / 1023.);
    let format = kCVPixelFormatType_420YpCbCr10BiPlanarFullRange;
    filled(
        format,
        code(y),
        [chroma(b - y, kb), chroma(r - y, kr)],
        Coded::Pq,
    )
}

/// A PQ grey of `nits`, in video range: the surface, and the light its
/// samples hold, relative to SDR white.
fn pq_grey(nits: f32) -> (CVPixelBuffer, f32) {
    let (buffer, held) = grey(nits_to_pq(nits), false, Coded::Pq);
    (buffer, pq_to_nits(held) / hdr::REFERENCE_WHITE_NITS)
}

/// `value` attached to `buffer` as `key`, as its color tags are.
fn attach(buffer: &CVPixelBuffer, key: CFStringRef, value: *const std::ffi::c_void) {
    unsafe {
        CVBufferSetAttachment(
            buffer.as_concrete_TypeRef(),
            key,
            value,
            kCVAttachmentMode_ShouldPropagate,
        );
    }
}

/// `buffer` drawn alone, by BT.2390's curve and `gamma`, on a screen whose
/// headroom is `headroom`: the light the screen shows, relative to SDR
/// white. The grey's every pixel is the same grey.
fn shown(buffer: &CVPixelBuffer, headroom: f32, gamma: f32) -> f32 {
    shown_to(None, buffer, headroom, gamma)
}

/// As `shown`, its video's peak `peak_nits`, if it's known.
fn shown_to(peak_nits: Option<f32>, buffer: &CVPixelBuffer, headroom: f32, gamma: f32) -> f32 {
    let look = crate::SurfaceLook {
        gamma,
        peak_nits,
        ..Default::default()
    };
    shown_as(buffer, look, OffscreenSurfaces::new(screen(), headroom))
}

/// The size of the screen a grey is drawn on.
fn screen() -> crate::Size<DevicePixels> {
    size(DevicePixels(SIDE as i32), DevicePixels(SIDE as i32))
}

/// `buffer` drawn alone as `look` says by `drawing`, as `shown` has it.
fn shown_as(
    buffer: &CVPixelBuffer,
    look: crate::SurfaceLook,
    mut drawing: OffscreenSurfaces,
) -> f32 {
    let bounds: Bounds<Pixels> = Bounds::new(
        point(px(0.), px(0.)),
        size(px(SIDE as f32), px(SIDE as f32)),
    );
    let drawn = drawing.draw(&[(bounds, buffer.clone(), look)]);
    let [r, g, b, a] = drawn[drawn.len() / 2 + SIDE / 2];
    assert_eq!(a, 1.);
    assert!(
        (r - g).abs() <= 1e-3 * r && (r - b).abs() <= 1e-3 * r,
        "{r} {g} {b} isn't grey"
    );
    assert!(drawn.iter().all(|pixel| *pixel == [r, g, b, a]));
    srgb_decode(r)
}

/// `buffer` drawn alone as `look` says by `drawing`: the light the screen
/// shows in red, green and blue, relative to SDR white, those under none,
/// outside sRGB's gamut, below 0, as extended sRGB has them. Each pixel is
/// the same.
fn shown_color(
    buffer: &CVPixelBuffer,
    look: crate::SurfaceLook,
    mut drawing: OffscreenSurfaces,
) -> [f32; 3] {
    let bounds: Bounds<Pixels> = Bounds::new(
        point(px(0.), px(0.)),
        size(px(SIDE as f32), px(SIDE as f32)),
    );
    let drawn = drawing.draw(&[(bounds, buffer.clone(), look)]);
    let [r, g, b, a] = drawn[drawn.len() / 2 + SIDE / 2];
    assert_eq!(a, 1.);
    assert!(drawn.iter().all(|pixel| *pixel == [r, g, b, a]));
    [r, g, b].map(|c| c.signum() * srgb_decode(c.abs()))
}

/// The dimmest of `rgb`'s channels over its brightest.
fn dimmest_share(rgb: [f32; 3]) -> f32 {
    rgb[0].min(rgb[1]).min(rgb[2]) / rgb[0].max(rgb[1]).max(rgb[2])
}

/// `light`, relative to SDR white, fitted by BT.2390's curve under
/// `headroom` for a video whose peak is `peak` nits where it's known.
fn fitted(light: f32, headroom: f32, peak: Option<f32>) -> f32 {
    let Fit::Bt2390(curve) = ToneCurve::Bt2390.fitted(headroom, peak) else {
        unreachable!("BT.2390's curve fits as BT.2390's");
    };
    curve.light(light)
}

/// Whether `shown` is `expected`, to a hundredth of it.
fn assert_near(shown: f32, expected: f32, what: &str) {
    assert!(
        (shown - expected).abs() <= 0.01 * expected,
        "{what}: shown {shown}, not {expected}"
    );
}

/// PQ's light is shown as BT.2390 fits it. On a screen with room for its
/// every highlight, that leaves it as it is, past the black it raises.
#[test]
fn pq_is_shown_as_the_light_it_codes() {
    for nits in [5., 100., 203., 600.] {
        let (buffer, light) = pq_grey(nits);
        let on_screen = shown(&buffer, 64., 1.);
        assert_near(on_screen, fitted(light, 64., None), &format!("{nits} nits"));
        if nits >= 100. {
            assert_near(on_screen, light, &format!("{nits} nits, left alone"));
        }
    }
}

/// A 10-bit surface tagged with neither PQ nor HLG is SDR: its signal is
/// shown as it is, as an 8-bit one's, bent by the gamma, whatever the
/// screen's headroom.
#[test]
fn a_10_bit_surface_tagged_sdr_is_shown_as_it_is() {
    for full in [false, true] {
        for signal in [0.25, 0.5, 1.] {
            let (sdr, held) = grey(signal, full, Coded::Sdr);
            assert!(!is_hdr(&sdr));
            for (headroom, gamma) in [(1., 1.), (64., 1.), (64., 2.)] {
                let on_screen = shown(&sdr, headroom, gamma);
                let expected = srgb_decode(held.powf(1. / gamma));
                let what = format!("signal {signal}, full {full}, {headroom}, {gamma}");
                assert_near(on_screen, expected, &what);
            }
            assert!(is_hdr(&grey(signal, full, Coded::Pq).0));
        }
    }
}

/// Full range and video range each code their own signal, and the same
/// signal is shown the same in either.
#[test]
fn full_range_and_video_range_are_each_shown_as_they_code() {
    for signal in [0.1, 0.5, 0.75] {
        let shown_in = |full| {
            let (buffer, held) = grey(signal, full, Coded::Pq);
            let light = pq_to_nits(held) / hdr::REFERENCE_WHITE_NITS;
            let on_screen = shown(&buffer, 64., 1.);
            let what = format!("{signal}, full {full}");
            assert_near(on_screen, fitted(light, 64., None), &what);
            on_screen
        };
        let (full, video) = (shown_in(true), shown_in(false));
        assert!(
            (full - video).abs() <= 0.02 * video,
            "{signal}: {full} and {video}"
        );
    }
}

/// Under a headroom of 2, a 1000 nit highlight is fitted to the peak its
/// video's look gives; without one, or with one that's no peak, to 1000
/// nits, which it then reaches the headroom at. The same buffer is drawn
/// by each look's own.
#[test]
fn a_highlight_is_fitted_to_the_peak_its_look_gives_or_to_1000_nits() {
    let headroom = 2.;
    let (buffer, light) = pq_grey(1000.);
    let to_its_peak = fitted(light, headroom, Some(4000.));
    let to_1000 = fitted(light, headroom, None);
    assert!(
        to_its_peak < 0.95 * to_1000,
        "{to_its_peak} and {to_1000} too alike"
    );
    assert_near(to_1000, headroom, "1000 nits at the headroom");
    assert_near(
        shown_to(Some(4000.), &buffer, headroom, 1.),
        to_its_peak,
        "its peak given",
    );

    assert_near(shown(&buffer, headroom, 1.), to_1000, "no peak");
    for no_peak in [0., -4000., f32::NAN, f32::INFINITY] {
        assert_near(
            shown_to(Some(no_peak), &buffer, headroom, 1.),
            to_1000,
            &format!("a peak of {no_peak}"),
        );
    }
}

/// A video's peak is shown at the screen's headroom whatever gamma bends
/// what's drawn, as the headroom it's fitted under is bent first.
#[test]
fn a_videos_peak_is_shown_at_the_headroom_whatever_the_gamma() {
    let headroom = 2.;
    for gamma in [1., 0.9, 1.2] {
        let (buffer, _) = pq_grey(4000.);
        assert_near(
            shown_to(Some(4000.), &buffer, headroom, gamma),
            headroom,
            &format!("gamma {gamma}"),
        );
    }
    // Fitted under the headroom itself, gamma would take it elsewhere.
    let unbent = srgb_decode(srgb_encode(headroom).powf(1. / 1.2));
    assert!(unbent < 0.95 * headroom, "{unbent}");
}

/// A shot's trims for 100 nits, one made for a P3 display, brighter, then
/// one for a BT.709 display, darker: an SDR screen of either primaries shows
/// a grey by the trim made for its own, and one of neither by the first.
#[test]
fn a_shot_is_shown_by_its_trims_for_the_screens_primaries() {
    let made_for = |primaries, slope| Trim {
        primaries: Some(primaries),
        ..Trim::new(2081, [slope, 2048, 2048, 2048, 2048])
    };
    let shot = ShotCurve::new(
        [0, 1229, 3079],
        [2048; 3],
        3079,
        &[
            made_for(Primaries::DisplayP3, 2600),
            made_for(Primaries::Bt709, 1600),
        ],
    );
    let (buffer, light) = pq_grey(20.);
    let look = crate::SurfaceLook {
        shot_curve: Some(shot),
        ..Default::default()
    };
    let on = |primaries| {
        shown_as(
            &buffer,
            look.clone(),
            OffscreenSurfaces::new(screen(), 1.).on_screen_of(primaries),
        )
    };
    let [bt709, p3] = [Primaries::Bt709, Primaries::DisplayP3].map(|primaries| {
        let shown = on(primaries);
        let fitted = shot.fitted(GRADED_WHITE_NITS, primaries).light(light);
        assert_near(shown, fitted, &format!("{primaries:?}"));
        shown
    });
    assert!(p3 > 1.2 * bt709, "{p3} {bt709}");
    assert_eq!(on(Primaries::Bt2020), p3);
    // A screen whose primaries it isn't told: BT.709's.
    assert_eq!(
        shown_as(&buffer, look, OffscreenSurfaces::new(screen(), 1.)),
        bt709
    );
}

/// A shot mastered on a BT.2020 display, by its level 9, of BT.2020's
/// green: a BT.709 screen shows the green squeezed into its gamut, as the
/// hdr crate squeezes it; a P3 screen, whose gamut is wider, less; and a
/// BT.2020 screen as it shows the shot without a level 9.
#[test]
fn a_shot_mastered_in_a_wider_gamut_is_squeezed_into_the_screens() {
    let plain = ShotCurve::new(
        [0, 1229, 3079],
        [2048; 3],
        3079,
        &[Trim::new(2081, [2048; 5])],
    );
    let mastered = plain.mastered_in(Gamut::of_level9(2, [[0; 2]; 3]));
    let buffer = pq_color([5., 40., 1.]);
    let on = |shot, primaries| {
        let look = crate::SurfaceLook {
            shot_curve: Some(shot),
            ..Default::default()
        };
        let drawing = OffscreenSurfaces::new(screen(), 1.).on_screen_of(primaries);
        shown_color(&buffer, look, drawing)
    };
    let outside = on(plain, Primaries::Bt709);
    assert!(dimmest_share(outside) < -0.1, "{outside:?}");
    let squeezed = on(mastered, Primaries::Bt709);
    let squeeze = mastered
        .squeeze(Primaries::Bt709, &mut hdr::Squeezes::default())
        .expect("a squeeze");
    let expected = squeeze.squeezed(outside, GRADED_WHITE_NITS);
    let brightest = expected.iter().fold(0f32, |most, c| most.max(c.abs()));
    for (shown, expected) in squeezed.iter().zip(expected) {
        assert!(
            (shown - expected).abs() <= 0.01 * brightest,
            "{squeezed:?}, not {expected:?}"
        );
    }
    assert!(dimmest_share(squeezed) > -0.02, "{squeezed:?}");
    let p3 = on(mastered, Primaries::DisplayP3);
    assert!(dimmest_share(p3) < dimmest_share(squeezed) - 0.05, "{p3:?}");
    assert_eq!(
        on(mastered, Primaries::Bt2020),
        on(plain, Primaries::Bt2020)
    );
}
