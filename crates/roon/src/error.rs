use std::{fmt, io};

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// It didn't answer in time.
    Timeout(String),
    /// It refused, saying this.
    Refused {
        request: String,
        said: String,
    },
    /// The user hasn't enabled the extension in Roon.
    NotEnabled,
    /// It isn't connected to now.
    Unreachable,
    /// The session is over.
    Ended,
}

pub type Result<T> = std::result::Result<T, Error>;

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "{err}"),
            Self::Timeout(request) => write!(f, "{request}: no answer in time"),
            Self::Refused { request, said } => write!(f, "{request} refused: {said}"),
            Self::NotEnabled => write!(f, "the extension isn't enabled in Roon"),
            Self::Unreachable => write!(f, "the server can't be reached"),
            Self::Ended => write!(f, "the session is over"),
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

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}
