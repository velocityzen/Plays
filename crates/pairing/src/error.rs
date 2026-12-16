use std::fmt;

/// What went wrong pairing, or opening what the other side sealed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    /// The other side turned the PIN down, or its proof of it doesn't
    /// match.
    WrongPin,
    /// A password given as the PIN of transient pairing was turned down:
    /// it's asked for again.
    NeedsPassword,
    /// Pairing failed otherwise: the other side refused for now (busy,
    /// asking to wait, too many tries, not taking pairings), or a key or a
    /// signature doesn't match.
    Pairing(String),
    /// Pair-verify: the other side no longer knows this one, as after it's
    /// reset, or it isn't the one paired with.
    Forgotten(String),
    /// A message that isn't what pairing expects.
    Protocol(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub(crate) fn protocol(what: impl Into<String>) -> Self {
        Self::Protocol(what.into())
    }

    pub(crate) fn pairing(what: impl Into<String>) -> Self {
        Self::Pairing(what.into())
    }

    pub(crate) fn forgotten(what: impl Into<String>) -> Self {
        Self::Forgotten(what.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongPin => f.write_str("the PIN is wrong"),
            Self::NeedsPassword => f.write_str("the password is wrong"),
            Self::Pairing(why) | Self::Forgotten(why) | Self::Protocol(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Error {}
