//! The credentials that a receiver accepts.
//!
//! They come from pairing with a PIN, or contain a password. Store them, and
//! use them for each connection. The pairing itself is in the `pairing` crate.

use std::fmt;

use pairing::Paired;
use pairing::hex::{hex, unhex, uuid};

/// The PIN for transient pairing, which every receiver that is open to
/// everyone accepts.
pub const TRANSIENT_PIN: &str = "3939";

/// The credentials for one receiver.
///
/// They are either the keys from pairing with a PIN, or a password. The debug
/// output does not contain secrets.
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub(crate) by: By,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum By {
    /// Pairing with its PIN, and the code it showed, while it's known.
    Pin {
        paired: Paired,
        code: Option<String>,
    },
    /// Its password, and an id of its own, which it's kept by.
    Password { id: String, password: String },
}

/// What starts a password's text.
const PASSWORD: &str = "password:";

impl Credentials {
    /// Creates credentials from a password, with a new random id.
    pub fn password(password: impl Into<String>) -> Self {
        Self {
            by: By::Password {
                id: uuid(),
                password: password.into(),
            },
        }
    }

    pub(crate) fn paired(paired: Paired) -> Self {
        Self {
            by: By::Pin { paired, code: None },
        }
    }

    /// Returns the id of the credentials, which is different for each pairing
    /// and each password. For a pairing, the receiver also stores it.
    pub fn id(&self) -> &str {
        match &self.by {
            By::Pin { paired, .. } => &paired.id,
            By::Password { id, .. } => id,
        }
    }

    /// What pairing left, if they're a pairing.
    pub(crate) fn pairing(&self) -> Option<&Paired> {
        match &self.by {
            By::Pin { paired, .. } => Some(paired),
            By::Password { .. } => None,
        }
    }

    /// Returns `true` if the credentials are a password.
    pub fn is_password(&self) -> bool {
        matches!(self.by, By::Password { .. })
    }

    /// Adds the code that the receiver showed during pairing.
    ///
    /// An AirPlay 1 TV can ask for this code again on each connection. A
    /// password does not change.
    pub fn with_code(self, code: impl Into<String>) -> Self {
        match self.by {
            By::Pin { paired, .. } => Self {
                by: By::Pin {
                    paired,
                    code: Some(code.into()),
                },
            },
            by @ By::Password { .. } => Self { by },
        }
    }

    /// Returns the code that the receiver showed during pairing, if it is
    /// known.
    pub fn code(&self) -> Option<&str> {
        match &self.by {
            By::Pin { code, .. } => code.as_deref(),
            By::Password { .. } => None,
        }
    }

    /// What a receiver asking by HTTP Digest is given: the code it showed,
    /// or its password.
    pub(crate) fn digest(&self) -> Option<&str> {
        match &self.by {
            By::Pin { code, .. } => code.as_deref(),
            By::Password { password, .. } => Some(password),
        }
    }

    /// Converts the credentials to text that you can store. Keep the text
    /// secret.
    ///
    /// The text does not contain the [`code`](Self::code), because the TV
    /// changes it.
    pub fn to_text(&self) -> String {
        match &self.by {
            By::Pin { paired, .. } => [
                hex(paired.id.as_bytes()),
                hex(&paired.secret),
                hex(paired.accessory.as_bytes()),
                hex(&paired.accessory_key),
            ]
            .join(":"),
            By::Password { id, password } => {
                format!(
                    "{PASSWORD}{}:{}",
                    hex(id.as_bytes()),
                    hex(password.as_bytes())
                )
            }
        }
    }

    /// Reads credentials from the text that [`to_text`](Self::to_text)
    /// returned.
    ///
    /// Returns `None` if the text is not valid.
    pub fn from_text(text: &str) -> Option<Self> {
        let text = text.trim();
        let text_of = |bytes: Vec<u8>| String::from_utf8(bytes).ok();
        if let Some(password) = text.strip_prefix(PASSWORD) {
            let mut fields = password.split(':').map(unhex);
            let id = text_of(fields.next()??)?;
            let password = text_of(fields.next()??)?;
            return fields.next().is_none().then_some(Self {
                by: By::Password { id, password },
            });
        }
        let mut fields = text.split(':').map(unhex);
        let id = text_of(fields.next()??)?;
        let secret = fields.next()??.try_into().ok()?;
        let accessory = text_of(fields.next()??)?;
        let accessory_key = fields.next()??.try_into().ok()?;
        fields.next().is_none().then(|| {
            Self::paired(Paired {
                id,
                secret,
                accessory,
                accessory_key,
            })
        })
    }
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("Credentials");
        debug.field("id", &self.id());
        if let Some(paired) = self.pairing() {
            debug.field("receiver", &paired.accessory);
        }
        debug.finish_non_exhaustive()
    }
}

#[cfg(test)]
#[path = "tests/credentials.rs"]
mod tests;
