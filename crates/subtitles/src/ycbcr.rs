//! The Y'CbCr encodings pictures come in, and ASS colors carried from the
//! one a script's YCbCr Matrix names to its video's, as VSFilter shows
//! them: encoded in the script's, then decoded in the video's.

/// The luma weights an encoding is named by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Matrix {
    Bt601,
    Bt709,
    Smpte240M,
    Fcc,
    Bt2020,
}

impl Matrix {
    /// Its luma weights, Kr and Kb.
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

/// How a picture's R'G'B' is encoded: by a matrix, in 8-bit codes of the
/// full range or (TV) from 16 to 235, and 240 for chroma.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct YCbCr {
    pub matrix: Matrix,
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
    /// The encoding a script's YCbCr Matrix names, as libass reads it:
    /// `TV.601`, `PC.709` and the rest, in any case; none for `None`, an
    /// empty one or one it doesn't know, whose colors are drawn as written.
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

    /// `color` (0xRRGGBBAA, as a `Look` has them), chosen for a picture
    /// in this encoding, as it shows on one in `video`'s: encoded in this
    /// one and decoded in that one, rounded to 8 bits at each step, as mpv
    /// carries them; its alpha as it is.
    #[must_use]
    pub fn carried(self, video: Self, color: u32) -> u32 {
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
