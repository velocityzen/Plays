//! The error type of the crate.

use std::fmt;

/// An error from the stream server.
///
/// The text in a variant gives the reason.
#[derive(Debug)]
pub enum Error {
    /// The server cannot open or read the media, or a file beside it.
    ///
    /// A canceled [`Server::add_cancellable`](crate::Server::add_cancellable)
    /// also returns this error.
    Source(String),
    /// The device cannot play the media in any form that the server can make.
    Unsupported(String),
    /// The device needs re-encoded video, and this computer has no hardware
    /// encoder for a codec that the device decodes.
    NoEncoder,
    /// The server cannot encode the video or the sound.
    Encode(String),
    /// The server cannot write the container or a segment in time.
    Mux(String),
    /// An input or output error, for example a port that is already in use.
    Io(std::io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Source(message) | Self::Encode(message) | Self::Mux(message) => {
                f.write_str(message)
            }
            Self::Unsupported(why) => write!(f, "the device can't play this: {why}"),
            Self::NoEncoder => f.write_str(
                "the device needs the video re-encoded, and this computer has no hardware \
                 encoder for a codec it plays",
            ),
            Self::Io(err) => err.fmt(f),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            _ => None,
        }
    }
}

impl From<std::io::Error> for Error {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err)
    }
}
