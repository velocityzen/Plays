use std::{fmt, io};

/// The reason that a request to a device failed.
#[derive(Debug)]
pub enum Error {
    /// A network connection or a thread failed.
    Io(io::Error),
    /// The device did not answer in time. Contains the name of the request.
    Timeout(String),
    /// The device refused a request.
    Refused {
        /// The name of the request.
        request: String,
        /// The reason that the device gave.
        reason: String,
    },
    /// The device sent something that does not follow the protocol. Contains a
    /// description.
    Protocol(String),
    /// The session is over, because the device is gone or another sender uses
    /// it.
    Ended,
    /// The device is not the one with the expected
    /// [`Fingerprint`](crate::Fingerprint). Another device can be pretending to
    /// be the original one.
    CertificateChanged,
}

/// The result of a request to a device.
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
            Self::Timeout(request) => write!(f, "no answer to {request}"),
            Self::Refused { request, reason } => write!(f, "{request} refused: {reason}"),
            Self::Protocol(what) => write!(f, "not Cast: {what}"),
            Self::Ended => write!(f, "the cast is over"),
            Self::CertificateChanged => {
                write!(f, "it shows another certificate than it did before")
            }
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
