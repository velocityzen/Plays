//! The accessory's side, which shows a PIN: pair-setup (M2, M4 and M6 out)
//! and pair-verify (M2 and M4 out). It pairs only with a PIN it was given
//! to show, and spends that PIN on the first try at it, right or wrong; a
//! PIN everyone knows, for transient pairing, only where it's given one.
//! Pair-verify takes only the controllers it paired with.

use std::fmt;

use ed25519_dalek::{Signer, SigningKey};
use sha2::Sha512;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::crypto::{self, message_nonce};
use crate::error::{Error, Result};
use crate::srp::{self, Group};
use crate::tlv8::{Tag, Tlv};
use crate::{TRANSIENT, USERNAME, code, key32, proves, verify_signature};

/// Who the accessory is: its pairing id, and its long-term key, kept to
/// prove itself with each time. Never shown in a log but for the id.
pub struct Identity {
    id: String,
    signing: SigningKey,
}

impl Identity {
    /// A new one, its key made at random.
    pub fn new(id: impl Into<String>) -> Self {
        Self::from_secret(id, rand::random())
    }

    /// One kept, from the seed of its key (`secret`).
    pub fn from_secret(id: impl Into<String>, secret: [u8; 32]) -> Self {
        Self {
            id: id.into(),
            signing: SigningKey::from_bytes(&secret),
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// The seed of its key, to keep.
    pub fn secret(&self) -> [u8; 32] {
        self.signing.to_bytes()
    }

    /// Its long-term public key, which controllers paired with know it by.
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

/// A controller paired with: its pairing id, and its long-term public key.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Controller {
    pub id: String,
    pub key: [u8; 32],
}

/// What a pairing message led to.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// More to come.
    Going,
    /// Pair-setup with the PIN done: this controller is paired now, and
    /// among `Accessory::paired`.
    Paired(Controller),
    /// A session's secret: transient pair-setup's, or pair-verify's, which
    /// says which controller it is.
    Secret {
        secret: Vec<u8>,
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

/// A pair-setup under way.
struct Underway {
    server: srp::Server,
    transient: bool,
    /// Once the controller has proven the PIN.
    session: Option<srp::Session>,
}

/// Pair-verify under way on one connection: the accessory's public key,
/// the controller's, and what they share.
#[derive(Default)]
pub struct Verifying {
    keys: Option<([u8; 32], [u8; 32], [u8; 32])>,
}

/// An accessory's pairing: who it is, the controllers it paired with, the
/// PIN it shows, if any, and the one pair-setup it has under way.
pub struct Accessory {
    identity: Identity,
    paired: Vec<Controller>,
    pin: Option<Pin>,
    /// The PIN of transient pairing, where it's taken.
    transient: Option<String>,
    setup: Option<Underway>,
}

impl Accessory {
    /// Taking no PIN yet, nor transient pairing; pair-verify takes
    /// `paired`.
    pub fn new(identity: Identity, paired: Vec<Controller>) -> Self {
        Self {
            identity,
            paired,
            pin: None,
            transient: None,
            setup: None,
        }
    }

    pub fn identity(&self) -> &Identity {
        &self.identity
    }

    /// The controllers paired with, oldest first.
    pub fn paired(&self) -> &[Controller] {
        &self.paired
    }

    /// No longer take the controller paired as `id`: pair-verify refuses
    /// it from now on. Whether it was paired.
    pub fn forget(&mut self, id: &str) -> bool {
        let before = self.paired.len();
        self.paired.retain(|controller| controller.id != id);
        self.paired.len() != before
    }

    /// Take `pin` for pair-setup, for one try: right or wrong, it's spent
    /// then. A pair-setup under way with another PIN starts over.
    pub fn offer_pin(&mut self, pin: &str) {
        self.set_pin(pin, false);
    }

    /// Take `pin` for pair-setup as many times as it's tried, as a TV that
    /// always shows the same one does.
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

    /// Take no PIN: pair-setup is refused until another is offered.
    pub fn withdraw_pin(&mut self) {
        self.pin = None;
        self.setup = None;
    }

    /// Whether a PIN waits to be tried.
    pub fn has_pin(&self) -> bool {
        self.pin.is_some()
    }

    /// The PIN pair-setup takes now, if any: the one a TV shows.
    pub fn pin(&self) -> Option<&str> {
        self.pin.as_ref().map(|pin| pin.code.as_str())
    }

    /// Take `pin` for transient pairing, which gives a session without a
    /// pairing: a PIN everyone knows, or a password.
    pub fn take_transient(&mut self, pin: &str) {
        self.transient = Some(pin.to_owned());
    }

    fn refuse(state: u8, code: u8) -> Vec<u8> {
        Tlv::new()
            .byte(Tag::State, state)
            .byte(Tag::Error, code)
            .encode()
    }

    /// The answer to a pair-setup message. One that can't be read is an
    /// error, and what was under way stays as it was.
    pub fn setup(&mut self, message: &[u8]) -> Result<(Vec<u8>, Outcome)> {
        let tlv = Tlv::decode(message)?;
        match tlv.state() {
            Some(1) => Ok(self.setup_m1(&tlv)),
            Some(3) => self.setup_m3(&tlv),
            Some(5) => self.setup_m5(&tlv),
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
            return (Self::refuse(2, code::UNAVAILABLE), Outcome::Going);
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
                return Ok((Self::refuse(4, code::AUTHENTICATION), Outcome::Going));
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
    fn setup_m5(&mut self, tlv: &Tlv) -> Result<(Vec<u8>, Outcome)> {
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
            return Ok((Self::refuse(6, code::AUTHENTICATION), Outcome::Going));
        };
        self.paired.retain(|paired| paired.id != controller.id);
        self.paired.push(controller.clone());

        let x = crypto::derive(
            &key,
            "Pair-Setup-Accessory-Sign-Salt",
            "Pair-Setup-Accessory-Sign-Info",
        );
        let ours = self.identity.public();
        let id = self.identity.id.as_bytes();
        let signature = self.identity.signing.sign(&[&x[..], id, &ours].concat());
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

    /// The answer to a pair-verify message, on the connection `verifying`
    /// is for. One that can't be read is an error, and what was under way
    /// stays as it was.
    pub fn verify(&self, verifying: &mut Verifying, message: &[u8]) -> Result<(Vec<u8>, Outcome)> {
        let tlv = Tlv::decode(message)?;
        match tlv.state() {
            Some(1) => self.verify_m1(verifying, &tlv),
            Some(3) => Ok(self.verify_m3(verifying, &tlv)),
            state => Err(Error::protocol(format!("pair-verify step {state:?}"))),
        }
    }

    /// M2, for M1: our ephemeral key, and who we are, signed.
    fn verify_m1(&self, verifying: &mut Verifying, tlv: &Tlv) -> Result<(Vec<u8>, Outcome)> {
        let theirs = key32(tlv.need(Tag::PublicKey)?)?;
        let secret = StaticSecret::from(rand::random::<[u8; 32]>());
        let ours = PublicKey::from(&secret).to_bytes();
        let shared = secret.diffie_hellman(&PublicKey::from(theirs)).to_bytes();
        let id = self.identity.id.as_bytes();
        let signature = self
            .identity
            .signing
            .sign(&[&ours[..], id, &theirs].concat());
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

    /// M4, for M3: the secret, where the controller proves it's one paired
    /// with; refused otherwise.
    fn verify_m3(&self, verifying: &mut Verifying, tlv: &Tlv) -> (Vec<u8>, Outcome) {
        let refused = (Self::refuse(4, code::AUTHENTICATION), Outcome::Going);
        let Some((ours, theirs, shared)) = verifying.keys.take() else {
            return refused;
        };
        let key = crypto::derive(
            &shared,
            "Pair-Verify-Encrypt-Salt",
            "Pair-Verify-Encrypt-Info",
        );
        let inner = tlv
            .need(Tag::EncryptedData)
            .and_then(|sealed| crypto::open(&key, message_nonce("PV-Msg03"), &[], sealed))
            .and_then(|inner| Tlv::decode(&inner));
        let Ok(inner) = inner else {
            return refused;
        };
        let (Ok(id), Ok(signature)) = (inner.need(Tag::Identifier), inner.need(Tag::Signature))
        else {
            return refused;
        };
        let proven = self
            .paired
            .iter()
            .find(|paired| paired.id.as_bytes() == id)
            .filter(|paired| {
                verify_signature(&paired.key, &[&theirs[..], id, &ours].concat(), signature).is_ok()
            });
        let Some(controller) = proven else {
            return refused;
        };
        (
            Tlv::new().byte(Tag::State, 4).encode(),
            Outcome::Secret {
                secret: shared.to_vec(),
                controller: Some(controller.id.clone()),
            },
        )
    }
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
