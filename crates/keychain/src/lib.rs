//! The system's keychain, to keep secrets in: macOS's login keychain, or
//! on Linux the Secret Service (GNOME Keyring, KWallet), in its default
//! collection. Each secret is text, kept by the service it's for and an
//! account. Where there's none to keep them in, or it's locked, each call
//! says so, asking nothing of the user.

use std::fmt;

#[cfg(target_os = "macos")]
#[path = "keychain+macos.rs"]
mod system;

#[cfg(target_os = "linux")]
#[path = "keychain+linux.rs"]
mod system;

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod system {
    use crate::Error;

    pub(crate) fn get(_: &str, _: &str) -> Result<Option<String>, Error> {
        Err(Error::new("there's no keychain here"))
    }

    pub(crate) fn set(_: &str, _: &str, _: &str, _: &str) -> Result<(), Error> {
        Err(Error::new("there's no keychain here"))
    }

    pub(crate) fn delete(_: &str, _: &str) -> Result<(), Error> {
        Err(Error::new("there's no keychain here"))
    }
}

/// The secrets of a service, as `Plays AirPlay`.
#[derive(Clone, Debug)]
pub struct Keychain {
    service: String,
}

/// Why the keychain didn't do as asked.
#[derive(Clone, Debug, PartialEq)]
pub struct Error(String);

impl Error {
    /// For `why`, as a keychain of a test's own says.
    pub fn new(why: impl Into<String>) -> Self {
        Self(why.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

impl Keychain {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    /// The secret kept as `account`, if one is.
    pub fn get(&self, account: &str) -> Result<Option<String>, Error> {
        system::get(&self.service, account)
    }

    /// Keep `secret` as `account`, in place of what was kept as it, called
    /// `label` where the keychain is shown.
    pub fn set(&self, account: &str, label: &str, secret: &str) -> Result<(), Error> {
        system::set(&self.service, account, label, secret)
    }

    /// No longer keep the secret kept as `account`, if one is.
    pub fn delete(&self, account: &str) -> Result<(), Error> {
        system::delete(&self.service, account)
    }
}

#[cfg(test)]
#[path = "tests/keychain.rs"]
mod tests;
