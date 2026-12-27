//! Stores secrets in the keychain of the operating system.
//!
//! On macOS, this crate uses the login keychain. On Linux, it uses the default
//! collection of the Secret Service, which GNOME Keyring and KWallet provide.
//!
//! A secret is a piece of text, identified by a service and an account. A
//! [`Keychain`] holds the secrets of one service. If there is no keychain, or
//! if it is locked, each call returns an error. No call asks the user for a
//! password.
//!
//! # Examples
//!
//! ```no_run
//! use keychain::Keychain;
//!
//! let keychain = Keychain::new("Example App");
//! keychain.set("alice", "Example App: alice", "secret token")?;
//! assert_eq!(keychain.get("alice")?.as_deref(), Some("secret token"));
//! keychain.delete("alice")?;
//! # Ok::<(), keychain::Error>(())
//! ```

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

/// The secrets of one service.
#[derive(Clone, Debug)]
pub struct Keychain {
    service: String,
}

/// The reason that a keychain operation failed.
#[derive(Clone, Debug, PartialEq)]
pub struct Error(String);

impl Error {
    /// Creates an error with this message. Use it in tests that replace the
    /// keychain with their own.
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
    /// Opens the secrets of `service`, such as `Plays AirPlay`.
    ///
    /// This function does not access the keychain, so it does not fail.
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    /// Returns the secret of `account`, or `None` if there is no such secret.
    ///
    /// # Errors
    ///
    /// Returns an error if the keychain is missing or locked, or if it refuses
    /// the request.
    pub fn get(&self, account: &str) -> Result<Option<String>, Error> {
        system::get(&self.service, account)
    }

    /// Stores `secret` for `account`, and replaces an earlier secret.
    ///
    /// The `label` is the name that the user sees in the keychain application
    /// of the system.
    ///
    /// # Errors
    ///
    /// Returns an error if the keychain is missing or locked, or if it refuses
    /// the request.
    pub fn set(&self, account: &str, label: &str, secret: &str) -> Result<(), Error> {
        system::set(&self.service, account, label, secret)
    }

    /// Deletes the secret of `account`. It is not an error if there is no such
    /// secret.
    ///
    /// # Errors
    ///
    /// Returns an error if the keychain is missing or locked, or if it refuses
    /// the request.
    pub fn delete(&self, account: &str) -> Result<(), Error> {
        system::delete(&self.service, account)
    }
}

#[cfg(test)]
#[path = "tests/keychain.rs"]
mod tests;
