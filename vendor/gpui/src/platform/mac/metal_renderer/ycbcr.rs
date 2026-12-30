//! Plays: how a surface's YCbCr samples code its picture: their bits and
//! range, by its pixel format, and their matrix, by its color tags. SDR and
//! HDR surfaces are both turned into R'G'B' by the matrix made of them here,
//! from the samples the decoder made, which nothing rounds on the way.

use core_foundation::string::CFStringRef;
use core_video::{
    image_buffer::{CVYCbCrMatrixGetIntegerCodePointForString, kCVImageBufferYCbCrMatrixKey},
    pixel_buffer::{
        CVPixelBuffer, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
        kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
        kCVPixelFormatType_420YpCbCr10BiPlanarFullRange,
        kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
    },
};
use metal::MTLPixelFormat;

use super::hdr_video::{code_point, is_hdr};

/// The weights of red and blue in luma.
type Weights = (f32, f32);

const BT709: Weights = (0.2126, 0.0722);
const BT601: Weights = (0.299, 0.114);
const BT2020: Weights = (0.2627, 0.0593);

/// How a surface's samples code its picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Coding {
    /// The bits of a sample's code: 8, a byte each, or 10, the top ones of
    /// two bytes.
    bits: u32,
    full_range: bool,
    weights: Weights,
}

impl Coding {
    /// `buffer`'s, if it's 4:2:0 in two planes. One not tagged with a
    /// matrix is taken to be in BT.601's, or in BT.2020's for HDR.
    pub(super) fn of(buffer: &CVPixelBuffer) -> Option<Self> {
        #[allow(non_upper_case_globals)]
        let (bits, full_range) = match buffer.get_pixel_format() {
            kCVPixelFormatType_420YpCbCr8BiPlanarFullRange => (8, true),
            kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange => (8, false),
            kCVPixelFormatType_420YpCbCr10BiPlanarFullRange => (10, true),
            kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange => (10, false),
            _ => return None,
        };
        // ITU-T H.273 code points.
        let to_code_point =
            |matrix: CFStringRef| unsafe { CVYCbCrMatrixGetIntegerCodePointForString(matrix) };
        let matrix = code_point(
            buffer,
            unsafe { kCVImageBufferYCbCrMatrixKey },
            to_code_point,
        );
        let weights = match matrix {
            Some(1) => BT709,
            Some(5) | Some(6) => BT601,
            Some(9) => BT2020,
            _ if is_hdr(buffer) => BT2020,
            _ => BT601,
        };
        Some(Self {
            bits,
            full_range,
            weights,
        })
    }

    /// The formats its luma and its chroma are read as textures in.
    pub(super) fn textures(&self) -> (MTLPixelFormat, MTLPixelFormat) {
        if self.bits > 8 {
            (MTLPixelFormat::R16Unorm, MTLPixelFormat::RG16Unorm)
        } else {
            (MTLPixelFormat::R8Unorm, MTLPixelFormat::RG8Unorm)
        }
    }

    /// The columns of the matrix from its samples, as `textures` reads them
    /// (y, cb, cr, 1), to nonlinear R'G'B', black 0 and white 1.
    pub(super) fn to_rgb(self) -> [[f32; 4]; 4] {
        let (kr, kb) = self.weights;
        let kg = 1. - kr - kb;
        let step = (1u32 << (self.bits - 8)) as f32;
        // What a sample reads as, times this, is its code.
        let to_code = if self.bits > 8 {
            65535. / (1u32 << (16 - self.bits)) as f32
        } else {
            255.
        };
        let (black, luma, chroma) = if self.full_range {
            let most = ((1u32 << self.bits) - 1) as f32;
            (0., most, most)
        } else {
            (16. * step, 219. * step, 224. * step)
        };
        let (y_scale, y_offset) = (to_code / luma, -black / luma);
        let (c_scale, c_offset) = (to_code / chroma, -128. * step / chroma);
        let cb = [0., -2. * kb * (1. - kb) / kg, 2. * (1. - kb)];
        let cr = [2. * (1. - kr), -2. * kr * (1. - kr) / kg, 0.];
        let offset = |i: usize| y_offset + c_offset * (cb[i] + cr[i]);
        [
            [y_scale, y_scale, y_scale, 0.],
            [cb[0] * c_scale, cb[1] * c_scale, cb[2] * c_scale, 0.],
            [cr[0] * c_scale, cr[1] * c_scale, cr[2] * c_scale, 0.],
            [offset(0), offset(1), offset(2), 1.],
        ]
    }
}

#[cfg(test)]
#[path = "tests/ycbcr.rs"]
mod tests;
