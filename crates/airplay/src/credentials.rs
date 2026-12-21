//! What lets Plays in to an AirPlay receiver, kept to connect with each
//! time: what pairing with the PIN it shows left (`pairing::Paired`), or
//! its password. Pairing itself, HomeKit's, is the `pairing` crate's.

use std::fmt;

use pairing::Paired;
use pairing::hex::{hex, unhex, uuid};

/// The PIN of transient pairing, which receivers open to everyone take.
pub const TRANSIENT_PIN: &str = "3939";

/// What lets Plays in to a receiver, kept to connect with each time: what
/// pairing with the PIN it shows left, verified on each connection, or the
/// password it asks for on each connection. With a pairing, the code it
/// showed, which an AirPlay 1 TV may ask for on each connection too: never
/// kept as text, as the TV changes it. Never shown in a log.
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
    /// A receiver's password, with an id of its own.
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

    /// Their own id, one of its own each time: a pairing's, which the
    /// receiver keeps, or a password's.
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

    /// Whether they're a password.
    pub fn is_password(&self) -> bool {
        matches!(self.by, By::Password { .. })
    }

    /// A pairing, with the code the receiver showed when paired with; a
    /// password as it is.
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

    /// The code the receiver showed when paired with, if it's known.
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

    /// As text to keep: a pairing's four fields in hex, by colons, the code
    /// not among them; or a password's id and password in hex, after
    /// `password:`.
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

    /// From what `to_text` gave.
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
