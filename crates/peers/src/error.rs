use std::{fmt, io};

/// The reason that a cast or a pairing failed.
#[derive(Debug)]
pub enum Error {
    /// A network connection or a thread failed.
    Io(io::Error),
    /// Pairing failed. For example, the PIN is wrong, or the receiver does not
    /// know this sender anymore.
    Pairing(pairing::Error),
    /// The receiver did not answer in time.
    Timeout,
    /// The receiver refused the request. Contains the reason.
    Refused(String),
    /// The receiver sent something that does not follow the protocol. Contains
    /// a description.
    Protocol(String),
    /// The cast is over, because the receiver is gone or its window was
    /// closed.
    Ended,
}

/// The result of a request to a receiver.
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub(crate) fn protocol(what: impl Into<String>) -> Self {
        Self::Protocol(what.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "{err}"),
            Self::Pairing(err) => write!(f, "{err}"),
            Self::Timeout => f.write_str("it didn't answer in time"),
            Self::Refused(why) => f.write_str(why),
            Self::Protocol(what) => write!(f, "it doesn't speak Plays: {what}"),
            Self::Ended => f.write_str("the cast is over"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(err) => Some(err),
            Self::Pairing(err) => Some(err),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<pairing::Error> for Error {
    fn from(err: pairing::Error) -> Self {
        Self::Pairing(err)
    }
}
