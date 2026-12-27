use std::{fmt, io};

/// The reason that a request to a server failed.
#[derive(Debug)]
pub enum Error {
    /// A network connection or a thread failed.
    Io(io::Error),
    /// The server did not answer in time. Contains the name of the request.
    Timeout(String),
    /// The server refused a request.
    Refused {
        /// The name of the request.
        request: String,
        /// The answer of the server.
        said: String,
    },
    /// The user has not enabled the extension in Roon.
    NotEnabled,
    /// There is no connection to the server.
    Unreachable,
    /// The session is over.
    Ended,
}

/// The result of a request to a server.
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
