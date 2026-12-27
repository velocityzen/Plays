use std::{fmt, io};

use crate::soap::Fault;

/// The reason that a request to a renderer failed.
#[derive(Debug)]
pub enum Error {
    /// A network connection or a thread failed.
    Io(io::Error),
    /// The renderer answered with an HTTP error.
    Http {
        /// The request that failed.
        request: String,
        /// The HTTP status code.
        status: u16,
    },
    /// The renderer refused an action.
    Upnp {
        /// The name of the action.
        action: String,
        /// The reason, as a UPnP error.
        fault: Fault,
        /// UPnP's number for it, which `fault` names.
        code: u16,
        /// The description that the renderer gave.
        description: String,
    },
    /// The renderer sent something that does not follow the protocol. Contains
    /// a description.
    Protocol(String),
    /// The renderer does not have a service that this operation needs.
    /// Contains the name of the service.
    Unsupported(&'static str),
    /// The session is over, because the renderer is gone or plays something
    /// else.
    Ended,
}

/// The result of a request to a renderer.
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub(crate) fn protocol(what: impl Into<String>) -> Self {
        Self::Protocol(what.into())
    }

    /// Whether the device seems to be gone, rather than refusing.
    pub(crate) fn is_unreachable(&self) -> bool {
        matches!(self, Self::Io(_))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "{err}"),
            Self::Http { request, status } => write!(f, "{request}: HTTP {status}"),
            Self::Upnp {
                action,
                code,
                description,
                ..
            } => write!(f, "{action} refused: {code} {description}"),
            Self::Protocol(what) => write!(f, "not UPnP: {what}"),
            Self::Unsupported(service) => write!(f, "the device has no {service}"),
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
