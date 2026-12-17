//! How opening a decoder, or copying a frame from the GPU, fails.

use std::fmt;

use ffmpeg::codec;
use ffmpeg_next as ffmpeg;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// FFmpeg has no decoder for the stream's codec.
    NoDecoder(codec::Id),
    /// The stream's decoder couldn't be opened, as FFmpeg says.
    Open(ffmpeg::Error),
    /// A frame couldn't be copied from the GPU, as FFmpeg says.
    Download(ffmpeg::Error),
}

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
