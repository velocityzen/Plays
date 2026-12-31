//! The color properties of a picture, from its decoder, stream or frame.
//!
//! `ffmpeg-next` reads these properties as Rust enums that do not cover every
//! number. A file can contain any number, because FFmpeg does not check all of
//! them. A number without a variant is undefined behavior in such an enum.
//! This module reads the numbers as integers ([`Tags`]). It then converts each
//! number that FFmpeg has no name for to "unspecified" ([`Colors`]).

use ffmpeg_next::format::Pixel;
use ffmpeg_next::util::color;
use ffmpeg_next::{codec, decoder, ffi, frame};

/// The color properties of a picture, as the numbers that FFmpeg stores.
///
/// The numbers can come unchecked from a file. The methods with the same names
/// as the fields return a value only if FFmpeg has a name for the number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tags {
    /// The range of the sample values, as a number of `AVColorRange`.
    pub range: u32,
    /// The matrix between Y'CbCr and R'G'B', as a number of `AVColorSpace`.
    pub space: u32,
    /// The color primaries, as a number of `AVColorPrimaries`.
    pub primaries: u32,
    /// The transfer function, as a number of `AVColorTransferCharacteristic`.
    pub transfer: u32,
}

impl Tags {
    /// Reads the color properties of a decoded frame.
    pub fn of_frame(frame: &frame::Video) -> Self {
        // SAFETY: the frame is valid while borrowed, and its fields are read
        // as the C ints they are, not as the Rust enums bound to them.
        unsafe {
            let raw = frame.as_ptr();
            Self {
                range: (&raw const (*raw).color_range).cast::<u32>().read(),
                space: (&raw const (*raw).colorspace).cast::<u32>().read(),
                primaries: (&raw const (*raw).color_primaries).cast::<u32>().read(),
                transfer: (&raw const (*raw).color_trc).cast::<u32>().read(),
            }
        }
    }

    /// Reads the color properties that a decoder currently reports.
    pub fn of_decoder(decoder: &decoder::Video) -> Self {
        // SAFETY: as for a frame, with the decoder's context.
        unsafe {
            let raw = decoder.as_ptr();
            Self {
                range: (&raw const (*raw).color_range).cast::<u32>().read(),
                space: (&raw const (*raw).colorspace).cast::<u32>().read(),
                primaries: (&raw const (*raw).color_primaries).cast::<u32>().read(),
                transfer: (&raw const (*raw).color_trc).cast::<u32>().read(),
            }
        }
    }

    /// Reads the color properties from the parameters of a stream. This works
    /// before anything is decoded.
    pub fn of_parameters(parameters: &codec::Parameters) -> Self {
        // SAFETY: as for a frame, with the stream's parameters.
        unsafe {
            let raw = parameters.as_ptr();
            Self {
                range: (&raw const (*raw).color_range).cast::<u32>().read(),
                space: (&raw const (*raw).color_space).cast::<u32>().read(),
                primaries: (&raw const (*raw).color_primaries).cast::<u32>().read(),
                transfer: (&raw const (*raw).color_trc).cast::<u32>().read(),
            }
        }
    }

    /// Returns the range of the sample values.
    ///
    /// Returns `None` if the range is unspecified, or if FFmpeg has no name
    /// for the number.
    pub fn range(&self) -> Option<ffi::AVColorRange> {
        RANGES.into_iter().find(|&named| named as u32 == self.range)
    }

    /// Returns the matrix between Y'CbCr and R'G'B'.
    ///
    /// Returns `None` if the matrix is unspecified, or if FFmpeg has no name
    /// for the number.
    pub fn space(&self) -> Option<ffi::AVColorSpace> {
        SPACES.into_iter().find(|&named| named as u32 == self.space)
    }

    /// Returns the color primaries.
    ///
    /// Returns `None` if the primaries are unspecified, or if FFmpeg has no
    /// name for the number.
    pub fn primaries(&self) -> Option<ffi::AVColorPrimaries> {
        PRIMARIES
            .into_iter()
            .find(|&named| named as u32 == self.primaries)
    }

    /// Returns the transfer function.
    ///
    /// Returns `None` if the function is unspecified, or if FFmpeg has no name
    /// for the number.
    pub fn transfer(&self) -> Option<ffi::AVColorTransferCharacteristic> {
        TRANSFERS
            .into_iter()
            .find(|&named| named as u32 == self.transfer)
    }

    /// Converts the numbers to the enums of `ffmpeg-next`. A number that
    /// FFmpeg has no name for becomes "unspecified".
    pub fn named(&self) -> Colors {
        Colors {
            range: self.range().map_or(color::Range::Unspecified, Into::into),
            space: self.space().map_or(color::Space::Unspecified, Into::into),
            primaries: self
                .primaries()
                .map_or(color::Primaries::Unspecified, Into::into),
            transfer: self
                .transfer()
                .map_or(color::TransferCharacteristic::Unspecified, Into::into),
        }
    }
}

/// The color properties of a picture, as enums of `ffmpeg-next`.
///
/// A property is unspecified if the file does not contain it, or if FFmpeg has
/// no name for its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Colors {
    /// The range of the sample values.
    pub range: color::Range,
    /// The matrix between Y'CbCr and R'G'B'.
    pub space: color::Space,
    /// The color primaries.
    pub primaries: color::Primaries,
    /// The transfer function.
    pub transfer: color::TransferCharacteristic,
}

impl Colors {
    /// Reads the color properties of a decoded frame.
    pub fn of_frame(frame: &frame::Video) -> Self {
        Tags::of_frame(frame).named()
    }

    /// Reads the color properties that a decoder currently reports.
    pub fn of_decoder(decoder: &decoder::Video) -> Self {
        Tags::of_decoder(decoder).named()
    }

    /// Reads the color properties from the parameters of a stream. This works
    /// before anything is decoded.
    pub fn of_parameters(parameters: &codec::Parameters) -> Self {
        Tags::of_parameters(parameters).named()
    }

    /// Writes the color properties to a frame. The samples do not change.
    pub fn label(self, frame: &mut frame::Video) {
        frame.set_color_range(self.range);
        frame.set_color_space(self.space);
        frame.set_color_primaries(self.primaries);
        frame.set_color_transfer_characteristic(self.transfer);
    }

    /// Returns these properties, with each unspecified one replaced by the one
    /// of `fallback`.
    pub fn or(self, fallback: Colors) -> Colors {
        fn either<T: PartialEq>(own: T, fallback: T, unspecified: T) -> T {
            if own == unspecified { fallback } else { own }
        }
        Colors {
            range: either(self.range, fallback.range, color::Range::Unspecified),
            space: either(self.space, fallback.space, color::Space::Unspecified),
            primaries: either(
                self.primaries,
                fallback.primaries,
                color::Primaries::Unspecified,
            ),
            transfer: either(
                self.transfer,
                fallback.transfer,
                color::TransferCharacteristic::Unspecified,
            ),
        }
    }
}

/// Returns `true` if pixels in `format` contain R'G'B' values, and not Y'CbCr
/// values.
pub fn is_rgb(format: Pixel) -> bool {
    format.descriptor().is_some_and(|descriptor| {
        // SAFETY: a descriptor is FFmpeg's own, static and never null.
        let flags = unsafe { (*descriptor.as_ptr()).flags };
        flags & u64::from(ffi::AV_PIX_FMT_FLAG_RGB.unsigned_abs()) != 0
    })
}

const RANGES: [ffi::AVColorRange; 2] = [
    ffi::AVColorRange::AVCOL_RANGE_MPEG,
    ffi::AVColorRange::AVCOL_RANGE_JPEG,
];

const SPACES: [ffi::AVColorSpace; 16] = {
    use ffi::AVColorSpace::*;
    [
        AVCOL_SPC_RGB,
        AVCOL_SPC_BT709,
        AVCOL_SPC_FCC,
        AVCOL_SPC_BT470BG,
        AVCOL_SPC_SMPTE170M,
        AVCOL_SPC_SMPTE240M,
        AVCOL_SPC_YCGCO,
        AVCOL_SPC_BT2020_NCL,
        AVCOL_SPC_BT2020_CL,
        AVCOL_SPC_SMPTE2085,
        AVCOL_SPC_CHROMA_DERIVED_NCL,
        AVCOL_SPC_CHROMA_DERIVED_CL,
        AVCOL_SPC_ICTCP,
        AVCOL_SPC_IPT_C2,
        AVCOL_SPC_YCGCO_RE,
        AVCOL_SPC_YCGCO_RO,
    ]
};

const PRIMARIES: [ffi::AVColorPrimaries; 11] = {
    use ffi::AVColorPrimaries::*;
    [
        AVCOL_PRI_BT709,
        AVCOL_PRI_BT470M,
        AVCOL_PRI_BT470BG,
        AVCOL_PRI_SMPTE170M,
        AVCOL_PRI_SMPTE240M,
        AVCOL_PRI_FILM,
        AVCOL_PRI_BT2020,
        AVCOL_PRI_SMPTE428,
        AVCOL_PRI_SMPTE431,
        AVCOL_PRI_SMPTE432,
        AVCOL_PRI_EBU3213,
    ]
};

const TRANSFERS: [ffi::AVColorTransferCharacteristic; 16] = {
    use ffi::AVColorTransferCharacteristic::*;
    [
        AVCOL_TRC_BT709,
        AVCOL_TRC_GAMMA22,
        AVCOL_TRC_GAMMA28,
        AVCOL_TRC_SMPTE170M,
        AVCOL_TRC_SMPTE240M,
        AVCOL_TRC_LINEAR,
        AVCOL_TRC_LOG,
        AVCOL_TRC_LOG_SQRT,
        AVCOL_TRC_IEC61966_2_4,
        AVCOL_TRC_BT1361_ECG,
        AVCOL_TRC_IEC61966_2_1,
        AVCOL_TRC_BT2020_10,
        AVCOL_TRC_BT2020_12,
        AVCOL_TRC_SMPTE2084,
        AVCOL_TRC_SMPTE428,
        AVCOL_TRC_ARIB_STD_B67,
    ]
};

#[cfg(test)]
#[path = "tests/colors.rs"]
mod tests;
