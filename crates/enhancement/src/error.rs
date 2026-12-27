//! The errors of this crate.

use std::fmt;

use ffmpeg_next as ffmpeg;

/// The reason that the enhancement layer cannot be decoded or composed.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// A frame of this layer is not 10-bit 4:2:0 video in main memory, with
    /// its first row at the top.
    NotTenBit(Layer),
    /// The sizes of the two layers do not match. The enhancement layer must
    /// have the size of the base layer, or half its width and height.
    Sizes {
        /// The width and the height of the enhancement layer in pixels.
        enhancement: (usize, usize),
        /// The width and the height of the base layer in pixels.
        base: (usize, usize),
    },
    /// FFmpeg has no memory for the named object.
    NoMemory(&'static str),
    /// This version of FFmpeg cannot separate the two layers of a track. The
    /// text names what is missing.
    NoSplit(&'static str),
    /// The FFmpeg filter `dovi_split`, which separates the two layers, cannot
    /// start.
    SplitStart(ffmpeg::Error),
    /// The decoder for the enhancement layer cannot be opened.
    Decoder(decoders::Error),
}

/// One of the two layers of Dolby Vision profile 7.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    /// The base layer, which is a complete HDR10 picture.
    Base,
    /// The enhancement layer, which contains the differences to the master.
    Enhancement,
}

/// A result with the [`Error`] of this crate.
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotTenBit(Layer::Base) => {
                write!(f, "the base layer isn't 10-bit 4:2:0, top down")
            }
            Self::NotTenBit(Layer::Enhancement) => {
                write!(f, "the enhancement layer isn't 10-bit 4:2:0, top down")
            }
            Self::Sizes { enhancement, base } => write!(
                f,
                "a {}x{} enhancement layer can't go with a {}x{} base layer",
                enhancement.0, enhancement.1, base.0, base.1
            ),
            Self::NoMemory(what) => write!(f, "no memory for {what}"),
            Self::NoSplit(what) => write!(f, "{what}"),
            Self::SplitStart(err) => write!(f, "dovi_split couldn't start: {err}"),
            Self::Decoder(err) => write!(f, "{err}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<decoders::Error> for Error {
    fn from(err: decoders::Error) -> Self {
        Self::Decoder(err)
    }
}
