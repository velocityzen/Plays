//! Color encodings of video, and the conversion of subtitle colors between
//! them.
//!
//! Video stores a color as brightness and two color differences (Y'CbCr). The
//! authors of older ASS scripts chose their colors for one such encoding. If
//! the video has another one, the colors must be converted to look as
//! intended.

/// The standard that gives the weights of red, green and blue in the
/// brightness.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matrix {
    /// BT.601, for standard definition video.
    Bt601,
    /// BT.709, for high definition video.
    Bt709,
    /// SMPTE 240M, for early high definition video.
    Smpte240M,
    /// FCC, for early analog color television.
    Fcc,
    /// BT.2020, for ultra high definition video.
    Bt2020,
}

impl Matrix {
    /// Returns the weights of red and blue, which are named Kr and Kb.
    #[must_use]
    pub const fn weights(self) -> (f32, f32) {
        match self {
            Self::Bt601 => (0.299, 0.114),
            Self::Bt709 => (0.2126, 0.0722),
            Self::Smpte240M => (0.212, 0.087),
            Self::Fcc => (0.30, 0.11),
            Self::Bt2020 => (0.2627, 0.0593),
        }
    }
}

/// A color encoding: a matrix and the range of its values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct YCbCr {
    /// Matrix of the encoding.
    pub matrix: Matrix,
    /// Whether the values use the full range from 0 to 255.
    ///
    /// Otherwise, the brightness goes from 16 to 235 and the color differences
    /// go from 16 to 240.
    pub full_range: bool,
}

/// The matrices a YCbCr Matrix names, after its `TV.` or `PC.`.
const NAMES: [(&str, Matrix); 4] = [
    ("601", Matrix::Bt601),
    ("709", Matrix::Bt709),
    ("240m", Matrix::Smpte240M),
    ("fcc", Matrix::Fcc),
];

impl YCbCr {
    /// Returns the encoding that the `YCbCr Matrix` line of a script names.
    ///
    /// Examples are `TV.601` and `PC.709`, in upper or lower case. Returns
    /// `None` for `None`, for an empty value and for an unknown name. The
    /// colors of such a script are drawn as written.
    #[must_use]
    pub fn named(value: &str) -> Option<Self> {
        let (range, name) = value.trim().split_once('.')?;
        let full_range = if range.eq_ignore_ascii_case("pc") {
            true
        } else if range.eq_ignore_ascii_case("tv") {
            false
        } else {
            return None;
        };
        let (_, matrix) = NAMES
            .into_iter()
            .find(|(known, _)| name.eq_ignore_ascii_case(known))?;
        Some(Self { matrix, full_range })
    }

    /// Converts a color that was chosen for this encoding to a video with the
    /// encoding `video`.
    ///
    /// The color is `0xRRGGBBAA`, and its opacity does not change. It is
    /// converted to Y'CbCr with this encoding, and back to RGB with the
    /// encoding `video`, as VSFilter does.
    #[must_use]
    pub fn convert(self, video: Self, color: u32) -> u32 {
        if self == video {
            return color;
        }
        let [r, g, b, alpha] = color.to_be_bytes();
        let [r, g, b] = video.decoded(self.encoded([r, g, b]));
        u32::from_be_bytes([r, g, b, alpha])
    }

    /// Where its codes put black, how far above it white is, and how far
    /// chroma goes either way of 128, twice over.
    const fn levels(self) -> (f32, f32, f32) {
        if self.full_range {
            (0.0, 255.0, 255.0)
        } else {
            (16.0, 219.0, 224.0)
        }
    }

    /// The codes `rgb` is encoded as.
    fn encoded(self, rgb: [u8; 3]) -> [u8; 3] {
        let (kr, kb) = self.matrix.weights();
        let [r, g, b] = rgb.map(|c| f32::from(c) / 255.0);
        let y = kr * r + (1.0 - kr - kb) * g + kb * b;
        let cb = (b - y) / (2.0 * (1.0 - kb));
        let cr = (r - y) / (2.0 * (1.0 - kr));
        let (black, luma, chroma) = self.levels();
        [black + luma * y, 128.0 + chroma * cb, 128.0 + chroma * cr].map(code)
    }

    /// The R'G'B' the codes `ycbcr` decode to.
    fn decoded(self, ycbcr: [u8; 3]) -> [u8; 3] {
        let (kr, kb) = self.matrix.weights();
        let (black, luma, chroma) = self.levels();
        let [y, cb, cr] = ycbcr.map(f32::from);
        let y = (y - black) / luma;
        let (cb, cr) = ((cb - 128.0) / chroma, (cr - 128.0) / chroma);
        let r = y + 2.0 * (1.0 - kr) * cr;
        let b = y + 2.0 * (1.0 - kb) * cb;
        let g = (y - kr * r - kb * b) / (1.0 - kr - kb);
        [r, g, b].map(|c| code(c * 255.0))
    }
}

/// `value`, the nearest 8-bit code.
fn code(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

#[cfg(test)]
#[path = "tests/ycbcr.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/ycbcr_properties.rs"]
mod properties;
