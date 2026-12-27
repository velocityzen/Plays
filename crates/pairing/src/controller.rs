//! The controller, which is the side where the user types the PIN.
//!
//! The names of the methods are the numbers of the messages in the protocol. A
//! method that sends a message takes the answer to the message before it.
//!
//! - Pair-setup: call [`Setup::m1`], [`m3`](Setup::m3), [`m4`](Setup::m4),
//!   [`m5`](Setup::m5) and [`m6`](Setup::m6), in this order. Transient
//!   pair-setup ends with `m4`.
//! - Pair-verify: call [`Verify::m1`], [`m3`](Verify::m3) and
//!   [`m4`](Verify::m4), in this order.

use std::fmt;

use ed25519_dalek::{Signer, SigningKey};
use sha2::Sha512;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::crypto::{self, message_nonce};
use crate::error::{Error, Result};
use crate::hex::uuid;
use crate::srp::{self, Group};
use crate::tlv8::{Tag, Tlv};
use crate::{TRANSIENT, USERNAME, code, key32, proves, verify_signature};

/// The result of pairing, which the controller stores.
///
/// It contains a private key, so store it in a safe place. The
/// [`Debug`](std::fmt::Debug) output does not contain the key.
#[derive(Clone, PartialEq, Eq)]
pub struct Paired {
    /// The id of the controller. The accessory stores it too.
    pub id: String,
    /// The seed of the private key of the controller.
    pub secret: [u8; 32],
    /// The id of the accessory.
    pub accessory: String,
    /// The long-term public key of the accessory.
    pub accessory_key: [u8; 32],
}

impl fmt::Debug for Paired {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Paired")
            .field("id", &self.id)
            .field("accessory", &self.accessory)
            .finish_non_exhaustive()
    }
}

/// A received message, checked to be the step expected and not an error;
/// `refused` is what failing to authenticate means at this step.
fn received(bytes: &[u8], state: u8, refused: Error) -> Result<Tlv> {
    let tlv = Tlv::decode(bytes)?;
    if let Some(code) = tlv.get(Tag::Error).and_then(|code| code.first()) {
        return Err(match *code {
            code::AUTHENTICATION => refused,
            3 => Error::pairing("it asks to wait before trying again"),
            4 => Error::pairing("it has as many pairings as it keeps"),
            5 => Error::pairing("too many tries"),
            code::UNAVAILABLE => Error::pairing("it isn't taking pairings"),
            7 => Error::pairing("it's pairing with something else"),
            _ => Error::pairing("it refused"),
        });
    }
    if tlv.state() != Some(state) {
        return Err(Error::protocol(format!(
            "pairing step {:?} where {state} was expected",
            tlv.state()
        )));
    }
    Ok(tlv)
}

/// Pair-setup, from the side of the controller.
pub struct Setup {
    pin: String,
    transient: bool,
    /// Whether the PIN is a password, which a wrong one asks for again.
    password: bool,
    client: srp::Client,
    session: Option<srp::Session>,
    id: String,
    signing: SigningKey,
}

impl Setup {
    /// Starts pair-setup with the PIN that the accessory shows.
    pub fn new(pin: &str) -> Self {
        Self::start(pin, false)
    }

    /// Starts transient pair-setup with a PIN that everyone knows.
    pub fn transient(pin: &str) -> Self {
        Self::start(pin, true)
    }

    /// Starts transient pair-setup with the password of the accessory.
    pub fn transient_with_password(password: &str) -> Self {
        Self {
            password: true,
            ..Self::start(password, true)
        }
    }

    fn start(pin: &str, transient: bool) -> Self {
        Self {
            pin: pin.to_owned(),
            transient,
            password: false,
            client: srp::Client::new(Group::pairing(), &rand::random::<[u8; 32]>()),
            session: None,
            id: uuid(),
            signing: SigningKey::from_bytes(&rand::random()),
        }
    }

    /// What the accessory turning the PIN down means: a wrong password is
    /// asked for again.
    fn wrong(&self) -> Error {
        if self.password {
            Error::NeedsPassword
        } else {
            Error::WrongPin
        }
    }

    /// Returns the first message.
    pub fn m1(&self) -> Vec<u8> {
        let tlv = Tlv::new().byte(Tag::Method, 0).byte(Tag::State, 1);
        let tlv = if self.transient {
            tlv.byte(Tag::Flags, TRANSIENT)
        } else {
            tlv
        };
        tlv.encode()
    }

    /// Takes the answer to [`m1`](Self::m1), and returns the message that
    /// proves that this side knows the PIN.
    ///
    /// # Errors
    ///
    /// Returns an error if the accessory refuses, or if the answer is not
    /// valid.
    pub fn m3(&mut self, m2: &[u8]) -> Result<Vec<u8>> {
        let m2 = received(m2, 2, self.wrong())?;
        let session = self.client.session::<Sha512>(
            USERNAME,
            self.pin.as_bytes(),
            m2.need(Tag::Salt)?,
            m2.need(Tag::PublicKey)?,
        )?;
        let m3 = Tlv::new()
            .byte(Tag::State, 3)
            .with(Tag::PublicKey, self.client.public())
            .with(Tag::Proof, &session.proof)
            .encode();
        self.session = Some(session);
        Ok(m3)
    }

    /// Takes the answer to [`m3`](Self::m3), and returns the secret for this
    /// connection.
    ///
    /// # Errors
    ///
    /// Returns [`Error::WrongPin`] or [`Error::NeedsPassword`] if the PIN or
    /// the password is wrong. Returns another error if the accessory refuses,
    /// or if the answer is not valid.
    pub fn m4(&mut self, m4: &[u8]) -> Result<Vec<u8>> {
        let m4 = received(m4, 4, self.wrong())?;
        let session = self.session()?;
        if !proves(m4.need(Tag::Proof)?, &session.server_proof) {
            return Err(Error::pairing("the accessory's proof doesn't match"));
        }
        Ok(session.key.clone())
    }

    /// Returns the encrypted message that contains the id and the public key
    /// of this controller.
    ///
    /// # Errors
    ///
    /// Returns an error if [`m3`](Self::m3) has not succeeded.
    pub fn m5(&self) -> Result<Vec<u8>> {
        let key = &self.session()?.key;
        let x = crypto::derive(
            key,
            "Pair-Setup-Controller-Sign-Salt",
            "Pair-Setup-Controller-Sign-Info",
        );
        let public = self.signing.verifying_key().to_bytes();
        let signature = self
            .signing
            .sign(&[&x[..], self.id.as_bytes(), &public].concat());
        let inner = Tlv::new()
            .with(Tag::Identifier, self.id.as_bytes())
            .with(Tag::PublicKey, public)
            .with(Tag::Signature, signature.to_bytes())
            .encode();
        let sealed = crypto::seal(&self.encrypt_key()?, message_nonce("PS-Msg05"), &[], &inner);
        Ok(Tlv::new()
            .byte(Tag::State, 5)
            .with(Tag::EncryptedData, sealed)
            .encode())
    }

    /// Takes the answer to [`m5`](Self::m5), and returns the pairing to store.
    ///
    /// # Errors
    ///
    /// Returns an error if the accessory refuses, or if its signature is not
    /// valid.
    pub fn m6(&self, m6: &[u8]) -> Result<Paired> {
        let m6 = received(m6, 6, Error::WrongPin)?;
        let inner = crypto::open(
            &self.encrypt_key()?,
            message_nonce("PS-Msg06"),
            &[],
            m6.need(Tag::EncryptedData)?,
        )?;
        let inner = Tlv::decode(&inner)?;
        let accessory = inner.need(Tag::Identifier)?;
        let accessory_key = key32(inner.need(Tag::PublicKey)?)?;
        let x = crypto::derive(
            &self.session()?.key,
            "Pair-Setup-Accessory-Sign-Salt",
            "Pair-Setup-Accessory-Sign-Info",
        );
        verify_signature(
            &accessory_key,
            &[&x[..], accessory, &accessory_key].concat(),
            inner.need(Tag::Signature)?,
        )?;
        Ok(Paired {
            id: self.id.clone(),
            secret: self.signing.to_bytes(),
            accessory: String::from_utf8_lossy(accessory).into_owned(),
            accessory_key,
        })
    }

    fn session(&self) -> Result<&srp::Session> {
        self.session
            .as_ref()
            .ok_or_else(|| Error::protocol("pairing steps out of order"))
    }

    fn encrypt_key(&self) -> Result<[u8; 32]> {
        Ok(crypto::derive(
            &self.session()?.key,
            "Pair-Setup-Encrypt-Salt",
            "Pair-Setup-Encrypt-Info",
        ))
    }
}

const FORGOTTEN: &str = "it doesn't know this computer any more";

/// Pair-verify, from the side of the controller.
pub struct Verify {
    paired: Paired,
    secret: StaticSecret,
    public: PublicKey,
    shared: Option<[u8; 32]>,
}

impl Verify {
    /// Starts pair-verify with a stored pairing.
    pub fn new(paired: &Paired) -> Self {
        let secret = StaticSecret::from(rand::random::<[u8; 32]>());
        Self {
            paired: paired.clone(),
            public: PublicKey::from(&secret),
            secret,
            shared: None,
        }
    }

    /// Returns the first message.
    pub fn m1(&self) -> Vec<u8> {
        Tlv::new()
            .byte(Tag::State, 1)
            .with(Tag::PublicKey, self.public.as_bytes())
            .encode()
    }

    /// Takes the answer to [`m1`](Self::m1), makes sure that it comes from the
    /// paired accessory, and returns the next message.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unproven`] if the other side does not prove that it is
    /// the paired accessory. Do not delete the pairing in that case, because
    /// any device can send such an answer.
    pub fn m3(&mut self, m2: &[u8]) -> Result<Vec<u8>> {
        let m2 = received(m2, 2, Error::unproven("it turned verifying down"))?;
        let theirs = key32(m2.need(Tag::PublicKey)?)?;
        let shared = self
            .secret
            .diffie_hellman(&PublicKey::from(theirs))
            .to_bytes();
        let key = crypto::derive(
            &shared,
            "Pair-Verify-Encrypt-Salt",
            "Pair-Verify-Encrypt-Info",
        );
        let inner = crypto::open(
            &key,
            message_nonce("PV-Msg02"),
            &[],
            m2.need(Tag::EncryptedData)?,
        )?;
        let inner = Tlv::decode(&inner)?;
        let accessory = inner.need(Tag::Identifier)?;
        if accessory != self.paired.accessory.as_bytes() {
            return Err(Error::unproven("it isn't the one paired with"));
        }
        // Signed with another key, it's another accessory by the same
        // name: one reset, or another in its place.
        verify_signature(
            &self.paired.accessory_key,
            &[&theirs[..], accessory, self.public.as_bytes()].concat(),
            inner.need(Tag::Signature)?,
        )
        .map_err(|err| match err {
            Error::Pairing(why) => Error::Unproven(why),
            err => err,
        })?;

        let signing = SigningKey::from_bytes(&self.paired.secret);
        let id = self.paired.id.as_bytes();
        let signature = signing.sign(&[self.public.as_bytes(), id, &theirs[..]].concat());
        let inner = Tlv::new()
            .with(Tag::Identifier, id)
            .with(Tag::Signature, signature.to_bytes())
            .encode();
        self.shared = Some(shared);
        Ok(Tlv::new()
            .byte(Tag::State, 3)
            .with(
                Tag::EncryptedData,
                crypto::seal(&key, message_nonce("PV-Msg03"), &[], &inner),
            )
            .encode())
    }

    /// Takes the answer to [`m3`](Self::m3), and returns the secret for this
    /// connection.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Forgotten`] if the accessory does not know this
    /// controller anymore.
    pub fn m4(&self, m4: &[u8]) -> Result<[u8; 32]> {
        received(m4, 4, Error::forgotten(FORGOTTEN))?;
        self.shared
            .ok_or_else(|| Error::protocol("pairing steps out of order"))
    }
}

#[cfg(test)]
#[path = "tests/controller.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/controller_fuzz.rs"]
mod fuzz;
