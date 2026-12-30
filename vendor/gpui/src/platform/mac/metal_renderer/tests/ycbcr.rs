//! Plays: the matrix a surface is drawn by, against the codes that known
//! colors have in each format, range and matrix.

use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use core_video::buffer::{CVBufferSetAttachment, kCVAttachmentMode_ShouldPropagate};
use core_video::image_buffer::{
    kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ, kCVImageBufferTransferFunctionKey,
    kCVImageBufferYCbCrMatrix_ITU_R_601_4, kCVImageBufferYCbCrMatrix_ITU_R_709_2,
    kCVImageBufferYCbCrMatrix_ITU_R_2020,
};
use core_video::pixel_buffer::{
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelFormatType_32BGRA,
};

use super::*;

/// The formats a surface comes in, with the bits and the range of each.
const FORMATS: [(u32, u32, bool); 4] = [
    (kCVPixelFormatType_420YpCbCr8BiPlanarFullRange, 8, true),
    (kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, 8, false),
    (kCVPixelFormatType_420YpCbCr10BiPlanarFullRange, 10, true),
    (kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange, 10, false),
];

/// An empty buffer of `format`, tagged with `matrix` and `transfer`, if any.
fn tagged(
    format: u32,
    matrix: Option<CFStringRef>,
    transfer: Option<CFStringRef>,
) -> CVPixelBuffer {
    let key = unsafe { CFString::wrap_under_get_rule(kCVPixelBufferIOSurfacePropertiesKey) };
    let none: CFDictionary<CFString, CFType> = CFDictionary::from_CFType_pairs(&[]);
    let options = CFDictionary::from_CFType_pairs(&[(key, none.as_CFType())]);
    let buffer = CVPixelBuffer::new(format, 4, 4, Some(&options)).unwrap();
    let keys = unsafe {
        [
            (kCVImageBufferYCbCrMatrixKey, matrix),
            (kCVImageBufferTransferFunctionKey, transfer),
        ]
    };
    for (key, value) in keys {
        if let Some(value) = value {
            unsafe {
                CVBufferSetAttachment(
                    buffer.as_concrete_TypeRef(),
                    key,
                    value as *const _,
                    kCVAttachmentMode_ShouldPropagate,
                )
            };
        }
    }
    buffer
}

/// The codes of `rgb` by BT.2100's formulas: Y, Cb and Cr.
fn codes(rgb: [f32; 3], (kr, kb): Weights, bits: u32, full: bool) -> [f32; 3] {
    let [r, g, b] = rgb;
    let y = kr * r + (1. - kr - kb) * g + kb * b;
    let (cb, cr) = ((b - y) / (2. * (1. - kb)), (r - y) / (2. * (1. - kr)));
    let unit = (1 << (bits - 8)) as f32;
    let most = ((1 << bits) - 1) as f32;
    if full {
        [y * most, cb * most + 128. * unit, cr * most + 128. * unit]
    } else {
        [
            (219. * y + 16.) * unit,
            (224. * cb + 128.) * unit,
            (224. * cr + 128.) * unit,
        ]
    }
}

/// Each color's codes, as its format's textures read them, come out as the
/// color, by each matrix, and grey's without a tint.
#[test]
fn a_colors_codes_are_turned_back_into_it() {
    let matrices = unsafe {
        [
            (kCVImageBufferYCbCrMatrix_ITU_R_601_4, BT601),
            (kCVImageBufferYCbCrMatrix_ITU_R_709_2, BT709),
            (kCVImageBufferYCbCrMatrix_ITU_R_2020, BT2020),
        ]
    };
    for (format, bits, full) in FORMATS {
        for (matrix, weights) in matrices {
            let coding = Coding::of(&tagged(format, Some(matrix), None)).unwrap();
            let to_rgb = coding.to_rgb();
            for rgb in [
                [0., 0., 0.],
                [1., 1., 1.],
                [0.5, 0.5, 0.5],
                [1., 0., 0.],
                [0., 1., 0.],
                [0., 0., 1.],
                [0.8, 0.3, 0.1],
            ] {
                // A texture reads a byte over 255, two over 65535.
                let read = codes(rgb, weights, bits, full).map(|code| match bits {
                    8 => code / 255.,
                    _ => code * 64. / 65535.,
                });
                let [y, cb, cr] = read;
                let sample = [y, cb, cr, 1.];
                let shown = [0, 1, 2]
                    .map(|row| (0..4).map(|at| to_rgb[at][row] * sample[at]).sum::<f32>());
                let apart = (0..3).map(|at| (shown[at] - rgb[at]).abs());
                assert!(
                    apart.fold(0., f32::max) < 1e-4,
                    "{bits} bits, full {full}, {weights:?}: {shown:?}, not {rgb:?}"
                );
            }
        }
    }
}

/// A buffer that says no matrix is SDR's BT.601, or HDR's BT.2020, and its
/// samples are read as many bytes as they have.
#[test]
fn an_untagged_buffer_is_read_by_what_its_kind_uses() {
    let pq = unsafe { kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ };
    for (format, bits, full_range) in FORMATS {
        let weights = |transfer| Coding::of(&tagged(format, None, transfer)).unwrap().weights;
        assert_eq!(weights(None), BT601);
        // HDR has 10 bits.
        let as_hdr = if bits > 8 { BT2020 } else { BT601 };
        assert_eq!(weights(Some(pq)), as_hdr);

        let coding = Coding::of(&tagged(format, None, None)).unwrap();
        assert_eq!((coding.bits, coding.full_range), (bits, full_range));
        let wide = (MTLPixelFormat::R16Unorm, MTLPixelFormat::RG16Unorm);
        assert_eq!(coding.textures() == wide, bits > 8);
    }
}

/// A buffer of another format has no planes to read.
#[test]
fn a_buffer_of_another_format_has_no_coding() {
    let buffer = tagged(kCVPixelFormatType_32BGRA, None, None);
    assert_eq!(Coding::of(&buffer), None);
}
