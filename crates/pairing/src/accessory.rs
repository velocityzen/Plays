//! The accessory, which is the side that shows a PIN.
//!
//! The accessory answers messages M1, M3 and M5 of pair-setup, and messages M1
//! and M3 of pair-verify.
//!
//! - Pair-setup works only while the accessory has a PIN. An offered PIN can
//!   be tried once, whether the attempt succeeds or fails.
//! - Transient pairing works only if the accessory was given a PIN for it.
//! - Pair-verify accepts only controllers that are already paired.

use std::fmt;

use ed25519_dalek::{Signer, SigningKey};
use sha2::Sha512;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::crypto::{self, message_nonce};
use crate::error::{Error, Result};
use crate::srp::{self, Group};
use crate::tlv8::{Tag, Tlv};
use crate::{TRANSIENT, USERNAME, code, key32, proves, verify_signature};

/// The identity of an accessory, which is its id and its long-term key.
///
/// Store the [`secret`](Self::secret), so that paired controllers recognize
/// the accessory later. The [`Debug`](std::fmt::Debug) output contains only
/// the id.
pub struct Identity {
    id: String,
    signing: SigningKey,
}

impl Identity {
    /// Creates an identity with a new random key.
    pub fn new(id: impl Into<String>) -> Self {
        Self::from_secret(id, rand::random())
    }

    /// Restores an identity from a stored `secret`.
    pub fn from_secret(id: impl Into<String>, secret: [u8; 32]) -> Self {
        Self {
            id: id.into(),
            signing: SigningKey::from_bytes(&secret),
        }
    }

    /// Returns the id of the accessory.
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Returns the seed of the private key. Store it in a safe place.
    pub fn secret(&self) -> [u8; 32] {
        self.signing.to_bytes()
    }

    /// Returns the long-term public key. Paired controllers recognize the
    /// accessory by it.
    pub fn public(&self) -> [u8; 32] {
        self.signing.verifying_key().to_bytes()
    }
}

impl fmt::Debug for Identity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Identity")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// A controller that is paired with the accessory.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Controller {
    /// The id of the controller.
    pub id: String,
    /// The long-term public key of the controller.
    pub key: [u8; 32],
}

/// The result of a message from the controller.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// The exchange is not complete. Send the answer and wait for the next
    /// message.
    Going,
    /// Pair-setup is complete, and this controller is now paired. It is also
    /// in [`Accessory::paired`].
    Paired(Controller),
    /// Pair-verify or transient pair-setup is complete.
    Secret {
        /// The secret for this connection.
        secret: Vec<u8>,
        /// The id of the controller. It is `None` after transient pair-setup.
        controller: Option<String>,
    },
}

/// The PIN pair-setup takes.
struct Pin {
    code: String,
    /// Taken for as many tries as there are, as a TV that always shows the
    /// same one does; else for one try.
    kept: bool,
}

/// The PIN of an accessory, and the state of its one pair-setup.
///
/// Use it instead of an [`Accessory`] if you store the paired controllers
/// yourself. [`Identity::verify`] then answers pair-verify.
#[derive(Default)]
pub struct PinSetup {
    pin: Option<Pin>,
    /// The PIN of transient pairing, where it's taken.
    transient: Option<String>,
    setup: Option<Underway>,
}

/// A pair-setup under way.
struct Underway {
    server: srp::Server,
    transient: bool,
    /// Once the controller has proven the PIN.
    session: Option<srp::Session>,
}

/// The state of pair-verify on one connection. Use a new value for each
/// connection.
#[derive(Default)]
pub struct Verifying {
    keys: Option<([u8; 32], [u8; 32], [u8; 32])>,
}

/// The accessory side of pairing.
///
/// It holds the identity, the paired controllers, the current PIN and the
/// state of one pair-setup.
pub struct Accessory {
    identity: Identity,
    paired: Vec<Controller>,
    pins: PinSetup,
}

impl Accessory {
    /// Creates an accessory that is already paired with `paired`.
    ///
    /// It refuses pair-setup until you call [`offer_pin`](Self::offer_pin),
    /// [`keep_pin`](Self::keep_pin) or
    /// [`take_transient`](Self::take_transient).
    pub fn new(identity: Identity, paired: Vec<Controller>) -> Self {
        Self {
            identity,
            paired,
            pins: PinSetup::default(),
        }
    }

    /// Returns the identity of the accessory.
    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    /// Returns the paired controllers, with the oldest first.
    pub fn paired(&self) -> &[Controller] {
        &self.paired
    }

    /// Removes the pairing with the controller `id`, so that pair-verify
    /// refuses it.
    ///
    /// Returns `false` if there was no such pairing.
    pub fn forget(&mut self, id: &str) -> bool {
        let before = self.paired.len();
        self.paired.retain(|controller| controller.id != id);
        self.paired.len() != before
    }

    /// Accepts `pin` for one attempt at pair-setup, as
    /// [`PinSetup::offer_pin`] does.
    pub fn offer_pin(&mut self, pin: &str) {
        self.pins.offer_pin(pin);
    }

    /// Accepts `pin` for any number of attempts, like a TV that always shows
    /// the same PIN.
    pub fn keep_pin(&mut self, pin: &str) {
        self.pins.keep_pin(pin);
    }

    /// Removes the PIN. The accessory refuses pair-setup until it gets another
    /// one.
    pub fn withdraw_pin(&mut self) {
        self.pins.withdraw_pin();
    }

    /// Returns `true` if the accessory has a PIN for pair-setup.
    pub fn has_pin(&self) -> bool {
        self.pins.has_pin()
    }

    /// Returns the current PIN for pair-setup, if there is one.
    pub fn pin(&self) -> Option<&str> {
        self.pins.pin()
    }

    /// Accepts `pin` for transient pair-setup. This can be a password or a PIN
    /// that everyone knows.
    pub fn take_transient(&mut self, pin: &str) {
        self.pins.take_transient(pin);
    }

    /// Handles a pair-setup message, and returns the answer to send.
    ///
    /// A wrong PIN is not an error here. The answer tells the controller about
    /// it.
    ///
    /// # Errors
    ///
    /// Returns an error if the message cannot be read. The state does not
    /// change in that case.
    pub fn setup(&mut self, message: &[u8]) -> Result<(Vec<u8>, Outcome)> {
        let done = self.pins.setup(&self.identity, message)?;
        if let Outcome::Paired(controller) = &done.1 {
            self.paired.retain(|paired| paired.id != controller.id);
            self.paired.push(controller.clone());
        }
        Ok(done)
    }

    /// Handles a pair-verify message, and returns the answer to send.
    ///
    /// Pass the same `verifying` value for all messages of one connection.
    ///
    /// # Errors
    ///
    /// Returns an error if the message cannot be read. The state does not
    /// change in that case.
    pub fn verify(&self, verifying: &mut Verifying, message: &[u8]) -> Result<(Vec<u8>, Outcome)> {
        self.identity.verify(verifying, message, |id| {
            let paired = self.paired.iter().find(|paired| paired.id == id);
            paired.map(|paired| paired.key)
        })
    }
}

impl PinSetup {
    /// Accepts `pin` for one attempt at pair-setup.
    ///
    /// The PIN is not valid after the attempt, whether it succeeds or fails. A
    /// pair-setup that uses a different PIN starts again.
    pub fn offer_pin(&mut self, pin: &str) {
        self.set_pin(pin, false);
    }

    /// Accepts `pin` for any number of attempts, like a TV that always shows
    /// the same PIN.
    pub fn keep_pin(&mut self, pin: &str) {
        self.set_pin(pin, true);
    }

    fn set_pin(&mut self, pin: &str, kept: bool) {
        self.pin = Some(Pin {
            code: pin.to_owned(),
            kept,
        });
        self.setup = None;
    }

    /// Removes the PIN. The accessory refuses pair-setup until it gets another
    /// one.
    pub fn withdraw_pin(&mut self) {
        self.pin = None;
        self.setup = None;
    }

    /// Returns `true` if the accessory has a PIN for pair-setup.
    pub fn has_pin(&self) -> bool {
        self.pin.is_some()
    }

    /// Returns the current PIN for pair-setup, if there is one.
    pub fn pin(&self) -> Option<&str> {
        self.pin.as_ref().map(|pin| pin.code.as_str())
    }

    /// Accepts `pin` for transient pair-setup. This can be a password or a PIN
    /// that everyone knows.
    pub fn take_transient(&mut self, pin: &str) {
        self.transient = Some(pin.to_owned());
    }

    /// Handles a pair-setup message, and returns the answer to send.
    ///
    /// A wrong PIN is not an error here. The answer tells the controller about
    /// it.
    ///
    /// # Errors
    ///
    /// Returns an error if the message cannot be read. The state does not
    /// change in that case.
    pub fn setup(&mut self, identity: &Identity, message: &[u8]) -> Result<(Vec<u8>, Outcome)> {
        let tlv = Tlv::decode(message)?;
        match tlv.state() {
            Some(1) => Ok(self.setup_m1(&tlv)),
            Some(3) => self.setup_m3(&tlv),
            Some(5) => self.setup_m5(identity, &tlv),
            state => Err(Error::protocol(format!("pair-setup step {state:?}"))),
        }
    }

    /// M2, for M1: the salt and public key for the PIN shown, or for the
    /// transient one; refused where there's none.
    fn setup_m1(&mut self, tlv: &Tlv) -> (Vec<u8>, Outcome) {
        let transient = tlv
            .get(Tag::Flags)
            .and_then(|flags| flags.first())
            .is_some_and(|flags| flags & TRANSIENT != 0);
        let pin = if transient {
            self.transient.as_deref()
        } else {
            self.pin.as_ref().map(|pin| pin.code.as_str())
        };
        let Some(pin) = pin else {
            self.setup = None;
            return (refuse(2, code::UNAVAILABLE), Outcome::Going);
        };
        let salt: [u8; 16] = rand::random();
        let server = srp::Server::new::<Sha512>(
            Group::pairing(),
            USERNAME,
            pin.as_bytes(),
            &salt,
            &rand::random::<[u8; 32]>(),
        );
        let reply = Tlv::new()
            .byte(Tag::State, 2)
            .with(Tag::Salt, salt)
            .with(Tag::PublicKey, server.public())
            .encode();
        self.setup = Some(Underway {
            server,
            transient,
            session: None,
        });
        (reply, Outcome::Going)
    }

    /// M4, for M3: proof that the controller knows the PIN, which is spent
    /// unless it's kept; a transient pairing's secret is ready then.
    fn setup_m3(&mut self, tlv: &Tlv) -> Result<(Vec<u8>, Outcome)> {
        let underway = self
            .setup
            .as_ref()
            .filter(|underway| underway.session.is_none())
            .ok_or_else(|| Error::protocol("M3 before M1"))?;
        let public = tlv.need(Tag::PublicKey)?;
        let proof = tlv.need(Tag::Proof)?;
        let transient = underway.transient;
        let session = underway.server.session::<Sha512>(USERNAME, public);
        if !transient && self.pin.as_ref().is_some_and(|pin| !pin.kept) {
            self.pin = None;
        }
        let session = match session {
            Ok(session) if proves(proof, &session.proof) => session,
            _ => {
                self.setup = None;
                return Ok((refuse(4, code::AUTHENTICATION), Outcome::Going));
            }
        };
        let reply = Tlv::new()
            .byte(Tag::State, 4)
            .with(Tag::Proof, &session.server_proof)
            .encode();
        if transient {
            self.setup = None;
            let secret = session.key;
            return Ok((
                reply,
                Outcome::Secret {
                    secret,
                    controller: None,
                },
            ));
        }
        if let Some(underway) = &mut self.setup {
            underway.session = Some(session);
        }
        Ok((reply, Outcome::Going))
    }

    /// M6, for M5: the controller's long-term key taken, and ours given.
    fn setup_m5(&mut self, identity: &Identity, tlv: &Tlv) -> Result<(Vec<u8>, Outcome)> {
        let key = self
            .setup
            .as_ref()
            .and_then(|underway| underway.session.as_ref())
            .map(|session| session.key.clone())
            .ok_or_else(|| Error::protocol("M5 before M3"))?;
        let encrypt = crypto::derive(&key, "Pair-Setup-Encrypt-Salt", "Pair-Setup-Encrypt-Info");
        let opened = crypto::open(
            &encrypt,
            message_nonce("PS-Msg05"),
            &[],
            tlv.need(Tag::EncryptedData)?,
        )
        .and_then(|inner| Tlv::decode(&inner));
        // Whatever comes now ends this pair-setup.
        self.setup = None;
        let Some(controller) = opened.ok().and_then(|inner| controller_of(&key, &inner)) else {
            return Ok((refuse(6, code::AUTHENTICATION), Outcome::Going));
        };
        let x = crypto::derive(
            &key,
            "Pair-Setup-Accessory-Sign-Salt",
            "Pair-Setup-Accessory-Sign-Info",
        );
        let ours = identity.public();
        let id = identity.id.as_bytes();
        let signature = identity.signing.sign(&[&x[..], id, &ours].concat());
        let inner = Tlv::new()
            .with(Tag::Identifier, id)
            .with(Tag::PublicKey, ours)
            .with(Tag::Signature, signature.to_bytes())
            .encode();
        let reply = Tlv::new()
            .byte(Tag::State, 6)
            .with(
                Tag::EncryptedData,
                crypto::seal(&encrypt, message_nonce("PS-Msg06"), &[], &inner),
            )
            .encode();
        Ok((reply, Outcome::Paired(controller)))
    }
}

fn refuse(state: u8, code: u8) -> Vec<u8> {
    Tlv::new()
        .byte(Tag::State, state)
        .byte(Tag::Error, code)
        .encode()
}

impl Identity {
    /// Handles a pair-verify message, and returns the answer to send.
    ///
    /// Pass the same `verifying` value for all messages of one connection.
    /// `key` returns the long-term public key of the controller with the given
    /// id, or `None` if it is not paired.
    ///
    /// # Errors
    ///
    /// Returns an error if the message cannot be read. The state does not
    /// change in that case.
    pub fn verify(
        &self,
        verifying: &mut Verifying,
        message: &[u8],
        key: impl FnOnce(&str) -> Option<[u8; 32]>,
    ) -> Result<(Vec<u8>, Outcome)> {
        let tlv = Tlv::decode(message)?;
        match tlv.state() {
            Some(1) => self.verify_m1(verifying, &tlv),
            Some(3) => Ok(verify_m3(verifying, &tlv, key)),
            state => Err(Error::protocol(format!("pair-verify step {state:?}"))),
        }
    }

    /// M2, for M1: our ephemeral key, and who we are, signed.
    fn verify_m1(&self, verifying: &mut Verifying, tlv: &Tlv) -> Result<(Vec<u8>, Outcome)> {
        let theirs = key32(tlv.need(Tag::PublicKey)?)?;
        let secret = StaticSecret::from(rand::random::<[u8; 32]>());
        let ours = PublicKey::from(&secret).to_bytes();
        let shared = secret.diffie_hellman(&PublicKey::from(theirs)).to_bytes();
        let id = self.id.as_bytes();
        let signature = (self.signing).sign(&[&ours[..], id, &theirs].concat());
        let inner = Tlv::new()
            .with(Tag::Identifier, id)
            .with(Tag::Signature, signature.to_bytes())
            .encode();
        let key = crypto::derive(
            &shared,
            "Pair-Verify-Encrypt-Salt",
            "Pair-Verify-Encrypt-Info",
        );
        let reply = Tlv::new()
            .byte(Tag::State, 2)
            .with(Tag::PublicKey, ours)
            .with(
                Tag::EncryptedData,
                crypto::seal(&key, message_nonce("PV-Msg02"), &[], &inner),
            )
            .encode();
        verifying.keys = Some((ours, theirs, shared));
        Ok((reply, Outcome::Going))
    }
}

/// M4, for M3: the secret, where the controller proves it's one paired
/// with, by its `key`; refused otherwise.
fn verify_m3(
    verifying: &mut Verifying,
    tlv: &Tlv,
    key: impl FnOnce(&str) -> Option<[u8; 32]>,
) -> (Vec<u8>, Outcome) {
    match proven(verifying, tlv, key) {
        Some((secret, controller)) => (
            Tlv::new().byte(Tag::State, 4).encode(),
            Outcome::Secret {
                secret,
                controller: Some(controller),
            },
        ),
        None => (refuse(4, code::AUTHENTICATION), Outcome::Going),
    }
}

/// The secret and the id of the controller whose signature in M3 the `key`
/// it's paired by proves.
fn proven(
    verifying: &mut Verifying,
    tlv: &Tlv,
    key: impl FnOnce(&str) -> Option<[u8; 32]>,
) -> Option<(Vec<u8>, String)> {
    let (ours, theirs, shared) = verifying.keys.take()?;
    let sealing = crypto::derive(
        &shared,
        "Pair-Verify-Encrypt-Salt",
        "Pair-Verify-Encrypt-Info",
    );
    let sealed = tlv.need(Tag::EncryptedData).ok()?;
    let inner = crypto::open(&sealing, message_nonce("PV-Msg03"), &[], sealed).ok()?;
    let inner = Tlv::decode(&inner).ok()?;
    let id = str::from_utf8(inner.need(Tag::Identifier).ok()?).ok()?;
    let signature = inner.need(Tag::Signature).ok()?;
    let signed = [&theirs[..], id.as_bytes(), &ours].concat();
    verify_signature(&key(id)?, &signed, signature).ok()?;
    Some((shared.to_vec(), id.to_owned()))
}

/// The controller M5's sealed part names, where its signature, made with
/// the session's `key`, proves it.
fn controller_of(key: &[u8], inner: &Tlv) -> Option<Controller> {
    let id = inner.need(Tag::Identifier).ok()?;
    let public = key32(inner.need(Tag::PublicKey).ok()?).ok()?;
    let x = crypto::derive(
        key,
        "Pair-Setup-Controller-Sign-Salt",
        "Pair-Setup-Controller-Sign-Info",
    );
    verify_signature(
        &public,
        &[&x[..], id, &public].concat(),
        inner.need(Tag::Signature).ok()?,
    )
    .ok()?;
    Some(Controller {
        id: String::from_utf8(id.to_vec()).ok()?,
        key: public,
    })
}

#[cfg(test)]
#[path = "tests/accessory_fuzz.rs"]
pub(crate) mod fuzz;
#[cfg(test)]
#[path = "tests/accessory_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/accessory.rs"]
mod tests;
