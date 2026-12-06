//! Why serving fails.

use std::fmt;

#[derive(Debug)]
pub enum Error {
    /// The media couldn't be opened or read.
    Source(String),
    /// The device can't play it, however it is served.
    Unsupported(String),
    /// The device needs video re-encoded, and this computer has no hardware
    /// encoder for a codec it decodes.
    NoEncoder,
    Encode(String),
    Mux(String),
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
