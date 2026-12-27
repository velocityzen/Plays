//! The errors of this crate.

use std::fmt;

use ffmpeg::codec;
use ffmpeg_next as ffmpeg;

/// The reason that a decoder cannot be opened, or that a frame cannot be
/// copied from the GPU.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// FFmpeg has no decoder for the codec of the stream.
    NoDecoder(codec::Id),
    /// FFmpeg cannot open the decoder.
    Open(ffmpeg::Error),
    /// FFmpeg cannot copy a frame from the GPU.
    Download(ffmpeg::Error),
}

/// A result with the [`Error`] of this crate.
pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoDecoder(id) => {
                let codec = format!("{id:?}").to_lowercase();
                write!(f, "there is no decoder for {codec}")
            }
            Self::Open(err) => write!(f, "opening the video decoder: {err}"),
            Self::Download(err) => write!(f, "copying a frame from the GPU failed: {err}"),
        }
    }
}

impl std::error::Error for Error {}
