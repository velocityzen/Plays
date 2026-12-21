use std::{fmt, io};

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// Pairing failed, as this says: a wrong PIN, or a receiver that
    /// doesn't know this Plays any more.
    Pairing(pairing::Error),
    /// The receiver didn't answer in time.
    Timeout,
    /// The receiver said no, and why.
    Refused(String),
    /// The receiver said something that isn't this protocol.
    Protocol(String),
    /// The cast is over: the receiver went, or its window closed.
    Ended,
}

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
