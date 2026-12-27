use std::fmt;

/// The reason that pairing or decryption failed.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Error {
    /// The PIN is wrong.
    WrongPin,
    /// The password for transient pairing is wrong. Ask the user for it again.
    NeedsPassword,
    /// Pairing failed for a different reason. Contains a description.
    ///
    /// For example, the other side is busy, had too many attempts, or does not
    /// accept pairings. A key or a signature can also be wrong.
    Pairing(String),
    /// The accessory does not know this controller anymore, so the user must
    /// pair again. Contains a description.
    ///
    /// The accessory proved its identity before it said this.
    Forgotten(String),
    /// The other side did not prove that it is the paired accessory. Contains
    /// a description.
    ///
    /// This happens when the accessory was reset, or when another device has
    /// its address.
    Unproven(String),
    /// A message does not follow the protocol. Contains a description.
    Protocol(String),
}

/// The result of a pairing operation.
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

    pub(crate) fn unproven(what: impl Into<String>) -> Self {
        Self::Unproven(what.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongPin => f.write_str("the PIN is wrong"),
            Self::NeedsPassword => f.write_str("the password is wrong"),
            Self::Pairing(why)
            | Self::Forgotten(why)
            | Self::Unproven(why)
            | Self::Protocol(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for Error {}
