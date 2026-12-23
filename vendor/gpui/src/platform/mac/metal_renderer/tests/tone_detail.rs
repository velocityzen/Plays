//! Plays: HDR surfaces whose Dolby Vision shot keeps tone detail, drawn by
//! Metal off screen, against the same drawn without it.

use core_foundation::base::{CFType, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use core_video::buffer::{CVBufferSetAttachment, kCVAttachmentMode_ShouldPropagate};
use core_video::image_buffer::{
    kCVImageBufferColorPrimaries_ITU_R_2020, kCVImageBufferColorPrimariesKey,
    kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ, kCVImageBufferTransferFunctionKey,
    kCVImageBufferYCbCrMatrix_ITU_R_2020, kCVImageBufferYCbCrMatrixKey,
};
use core_video::pixel_buffer::{
    CVPixelBuffer, kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey,
    kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
};
use hdr::{ActiveArea, ShotCurve, Trim, nits_to_pq, srgb_decode};

use super::super::OffscreenSurfaces;
use super::*;
use crate::{Bounds, DevicePixels, Pixels, point, px, size};

/// The surfaces' sides, in pixels.
const WIDTH: usize = 32;
const HEIGHT: usize = 16;

/// A PQ surface, video range and BT.2020, each of its columns a grey of
/// `nits(x)`.
fn columns(nits: impl Fn(usize) -> f32) -> CVPixelBuffer {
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
    let format = kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange;
    let buffer = CVPixelBuffer::new(format, WIDTH, HEIGHT, Some(&options)).unwrap();
    assert_eq!(buffer.lock_base_address(0), 0);
    let code = |x: usize| (64. + nits_to_pq(nits(x)) * 876.).round() as u16;
    for plane in 0..2 {
        let rows = buffer.get_height_of_plane(plane);
        let stride = buffer.get_bytes_per_row_of_plane(plane) / 2;
        // SAFETY: the buffer is locked, and its plane holds `rows` rows
        // of `stride` samples.
        let samples = unsafe {
            let base = buffer.get_base_address_of_plane(plane) as *mut u16;
            std::slice::from_raw_parts_mut(base, stride * rows)
        };
        for row in samples.chunks_mut(stride) {
            for (x, sample) in row.iter_mut().enumerate() {
                // Each 10-bit code in a 16-bit sample's top bits; Cb and Cr
                // in the middle, so grey.
                *sample = if plane == 0 && x < WIDTH {
                    code(x) << 6
                } else {
                    512 << 6
                };
            }
        }
    }
    buffer.unlock_base_address(0);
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
            (
                kCVImageBufferTransferFunctionKey,
                kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ,
            ),
        ]
    } {
        unsafe {
            CVBufferSetAttachment(
                buffer.as_concrete_TypeRef(),
                tag,
                value as *const _,
                kCVAttachmentMode_ShouldPropagate,
            );
        }
    }
    buffer
}

/// A 1,000-nit master's shot whose trim for 100 nits keeps tone detail of
/// `code`.
fn shot(code: u16) -> ShotCurve {
    let trim = Trim {
        tone_detail: code,
        ..Trim::new(2081, [2048; 5])
    };
    ShotCurve::new([0, 1229, 3079], [2048; 3], 3079, &[trim])
}

/// `buffer` drawn by `shot` on an SDR screen: the light of each pixel of
/// its middle row, relative to SDR white.
fn shown(buffer: &CVPixelBuffer, shot: ShotCurve) -> Vec<f32> {
    let at = size(DevicePixels(WIDTH as i32), DevicePixels(HEIGHT as i32));
    let bounds: Bounds<Pixels> = Bounds::new(
        point(px(0.), px(0.)),
        size(px(WIDTH as f32), px(HEIGHT as f32)),
    );
    let look = crate::SurfaceLook {
        shot_curve: Some(shot),
        ..Default::default()
    };
    let drawn = OffscreenSurfaces::new(at, 1.).draw(&[(bounds, buffer.clone(), look)]);
    drawn[WIDTH * (HEIGHT / 2)..][..WIDTH]
        .iter()
        .map(|&[r, g, b, a]| {
            assert_eq!(a, 1.);
            assert!(
                (r - g).abs() <= 1e-3 && (g - b).abs() <= 1e-3,
                "{r} {g} {b}"
            );
            srgb_decode(g)
        })
        .collect()
}

#[test]
fn a_shots_tone_detail_adds_back_the_contrast_its_fitting_flattens() {
    let stripes = columns(|x| if x % 2 == 0 { 150. } else { 250. });
    let contrast = |code| {
        let row = shown(&stripes, shot(code));
        row[WIDTH / 2 + 1] / row[WIDTH / 2]
    };
    let (none, half, all) = (contrast(0), contrast(2048), contrast(4095));
    assert!(none > 1., "the brighter stripe is the brighter: {none}");
    assert!(none < half && half < all, "{none}, {half}, {all}");
}

/// Stripes of 150 and 250 nits between bars of `bars` nits, 6 columns
/// wide, at the left and right.
fn pillarboxed(bars: f32) -> CVPixelBuffer {
    columns(|x| match x {
        6..26 if x % 2 == 0 => 150.,
        6..26 => 250.,
        _ => bars,
    })
}

/// A shot's tone detail is held within the picture its level 5 gives:
/// bars bright or black change none of it. Without a level 5, they change
/// its edges.
#[test]
fn a_shots_tone_detail_is_held_within_its_picture() {
    let pillars = ActiveArea::new([6, 6, 0, 0], [WIDTH as u32, HEIGHT as u32]);
    let held = shot(4095).filling(pillars);
    let (bright, dark) = (pillarboxed(1000.), pillarboxed(0.));
    let (on_bright, on_dark) = (shown(&bright, held), shown(&dark, held));
    assert_eq!(on_bright[6..26], on_dark[6..26]);
    let (on_bright, on_dark) = (shown(&bright, shot(4095)), shown(&dark, shot(4095)));
    let (a, b) = (on_bright[6], on_dark[6]);
    assert!((a - b).abs() > 1e-2 * b, "{a} and {b}");
}

#[test]
fn a_flat_picture_is_shown_alike_with_tone_detail_and_without() {
    let grey = columns(|_| 300.);
    let with = shown(&grey, shot(4095));
    let without = shown(&grey, shot(0));
    for (a, b) in with.iter().zip(&without) {
        assert!((a - b).abs() <= 1e-3 * b, "{a} and {b}");
    }
    // Across an edge, it adds contrast where the blur reaches, the dark
    // side darker and the bright side brighter; past the blur's reach, the
    // picture is flat again and shown as without.
    let edge = columns(|x| if x < WIDTH / 2 { 5. } else { 600. });
    let with = shown(&edge, shot(4095));
    let without = shown(&edge, shot(0));
    let (dark, bright) = (WIDTH / 2 - 1, WIDTH / 2);
    assert!(
        with[dark] < without[dark],
        "{} {}",
        with[dark],
        without[dark]
    );
    assert!(
        with[bright] >= without[bright],
        "{} {}",
        with[bright],
        without[bright]
    );
    for x in [0, 1, WIDTH - 2, WIDTH - 1] {
        assert!(
            (with[x] - without[x]).abs() <= 1e-3 * without[x],
            "{x}: {} and {}",
            with[x],
            without[x]
        );
    }
}
