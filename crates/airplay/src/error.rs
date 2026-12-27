use std::fmt;
use std::io;

/// The reason that a request to a receiver failed.
#[derive(Debug)]
pub enum Error {
    /// The receiver cannot be reached, or the connection closed.
    Io(io::Error),
    /// The receiver answered `request` with the status code `status`, which is
    /// not a success.
    Status { request: String, status: u16 },
    /// The receiver needs pairing with a PIN. Use
    /// [`PinPairing`](crate::PinPairing).
    NeedsPin,
    /// The receiver needs a password, or refused the one that it got. Use
    /// [`PasswordPairing`](crate::PasswordPairing).
    NeedsPassword,
    /// The pairing failed. The PIN was wrong, or the receiver is busy or asks
    /// to wait. Contains a description.
    Pairing(String),
    /// The receiver does not accept an earlier pairing anymore, for example
    /// after a reset. It can also be another receiver at the same address.
    /// Pair again with a PIN.
    Forgotten(String),
    /// The receiver refused this computer before pairing (`403 Forbidden`).
    /// Its settings allow only some senders, such as the devices of its own
    /// user.
    Refused,
    /// The receiver cannot play the media. Contains the domain and the code of
    /// the error in its player.
    Unplayable(String),
    /// The receiver sent something that does not follow the protocol. Contains
    /// a description.
    Protocol(String),
}

/// The result of a request to a receiver.
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub(crate) fn protocol(what: impl Into<String>) -> Self {
        Self::Protocol(what.into())
    }

    pub(crate) fn pairing(what: impl Into<String>) -> Self {
        Self::Pairing(what.into())
    }

    /// Returns `true` if the error means that the receiver is off, or not on
    /// the network.
    pub fn is_gone(&self) -> bool {
        matches!(self, Self::Io(_))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(err) => write!(f, "{err}"),
            Self::Status { request, status } => write!(f, "{request} was answered {status}"),
            Self::NeedsPin => f.write_str("it needs to be paired with the PIN it shows"),
            Self::NeedsPassword => f.write_str("it asks for its password"),
            Self::Pairing(why) => write!(f, "pairing failed: {why}"),
            Self::Forgotten(why) => write!(f, "to be paired again: {why}"),
            Self::Refused => f.write_str("it doesn't let this computer play to it"),
            Self::Unplayable(why) => write!(f, "it can't play this: {why}"),
            Self::Protocol(why) => f.write_str(why),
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

impl From<pairing::Error> for Error {
    fn from(err: pairing::Error) -> Self {
        match err {
            pairing::Error::WrongPin => Self::pairing(err.to_string()),
            pairing::Error::NeedsPassword => Self::NeedsPassword,
            pairing::Error::Pairing(why) => Self::Pairing(why),
            pairing::Error::Forgotten(why) | pairing::Error::Unproven(why) => Self::Forgotten(why),
            pairing::Error::Protocol(why) => Self::Protocol(why),
        }
    }
}

impl From<network::mdns::Error> for Error {
    fn from(err: network::mdns::Error) -> Self {
        match err {
            network::mdns::Error::Mdns(err) => Self::protocol(err.to_string()),
            network::mdns::Error::Io(err) => Self::Io(err),
        }
    }
}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}
