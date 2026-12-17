//! How splitting out, decoding or composing the enhancement layer fails.

use std::fmt;

use ffmpeg_next as ffmpeg;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// A layer's frame isn't 10-bit 4:2:0, stored top down.
    NotTenBit(Layer),
    /// The enhancement layer is neither as big as the base layer nor half
    /// as wide and as high: each one's width and height.
    Sizes {
        enhancement: (usize, usize),
        base: (usize, usize),
    },
    /// FFmpeg had no memory for what this names.
    NoMemory(&'static str),
    /// This FFmpeg can't split a track's enhancement layer out: what it
    /// lacks.
    NoSplit(&'static str),
    /// `dovi_split` couldn't start, as FFmpeg says.
    SplitStart(ffmpeg::Error),
    /// The enhancement layer's decoder couldn't be opened.
    Decoder(decoders::Error),
}

/// One of Dolby Vision profile 7's two layers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Base,
    Enhancement,
}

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
