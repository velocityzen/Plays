//! Pairing, as HomeKit has it. Pair-setup with the PIN a receiver shows
//! leaves both sides with each other's long-term Ed25519 key; transient
//! pair-setup, with a PIN everyone knows or a receiver's password, only
//! gives a session. Pair-verify then proves both sides on each
//! connection, for a session's secret.

use std::fmt;

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use sha2::Sha512;
use subtle::ConstantTimeEq;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::crypto::{self, message_nonce};
use crate::error::{Error, Result};
use crate::hex::{hex, unhex, uuid};
use crate::srp::{self, Group};
use crate::tlv8::{Tag, Tlv};

/// The PIN of transient pairing, which receivers open to everyone take.
pub const TRANSIENT_PIN: &str = "3939";

const USERNAME: &[u8] = b"Pair-Setup";
/// Asks for transient pairing, in M1's flags.
const TRANSIENT: u8 = 0x10;

const WRONG_PIN: &str = "the PIN is wrong";
const FORGOTTEN: &str = "it doesn't know this computer any more";

/// Whether `proof` is the one `expected`, compared in the same time however
/// much of it is right, so how long it takes gives nothing away.
fn proves(proof: &[u8], expected: &[u8]) -> bool {
    proof.ct_eq(expected).into()
}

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

/// What pairing with a PIN leaves: who we are to the receiver, and how to
/// tell it's the receiver.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Paired {
    /// Our pairing id, which the receiver keeps.
    pub id: String,
    /// The seed of our long-term key.
    pub secret: [u8; 32],
    /// The receiver's pairing id.
    pub receiver: String,
    /// The receiver's long-term public key.
    pub receiver_key: [u8; 32],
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
                hex(paired.receiver.as_bytes()),
                hex(&paired.receiver_key),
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
        let receiver = text_of(fields.next()??)?;
        let receiver_key = fields.next()??.try_into().ok()?;
        fields.next().is_none().then(|| {
            Self::paired(Paired {
                id,
                secret,
                receiver,
                receiver_key,
            })
        })
    }
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut debug = f.debug_struct("Credentials");
        debug.field("id", &self.id());
        if let Some(paired) = self.pairing() {
            debug.field("receiver", &paired.receiver);
        }
        debug.finish_non_exhaustive()
    }
}

/// A received message, checked to be the step expected and not an error;
/// `refused` is what failing to authenticate means at this step.
fn received(bytes: &[u8], state: u8, refused: Error) -> Result<Tlv> {
    let tlv = Tlv::decode(bytes)?;
    if let Some(code) = tlv.get(Tag::Error).and_then(|code| code.first()) {
        return Err(match code {
            2 => refused,
            3 => Error::pairing("it asks to wait before trying again"),
            4 => Error::pairing("it has as many pairings as it keeps"),
            5 => Error::pairing("too many tries"),
            6 => Error::pairing("it isn't taking pairings"),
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

fn key32(bytes: &[u8]) -> Result<[u8; 32]> {
    bytes
        .try_into()
        .map_err(|_| Error::protocol("a key that isn't 32 bytes"))
}

fn verify(key: &[u8; 32], message: &[u8], signature: &[u8]) -> Result<()> {
    let signature: [u8; 64] = signature
        .try_into()
        .map_err(|_| Error::protocol("a signature that isn't 64 bytes"))?;
    VerifyingKey::from_bytes(key)
        .and_then(|key| key.verify(message, &Signature::from_bytes(&signature)))
        .map_err(|_| Error::pairing("its signature doesn't match"))
}

/// Pair-setup, from our side: M1, M3 and M5 out, M2, M4 and M6 in.
pub struct Setup {
    pin: String,
    transient: bool,
    /// Whether the PIN is the receiver's password, which a wrong one asks
    /// for again.
    password: bool,
    client: srp::Client,
    session: Option<srp::Session>,
    id: String,
    signing: SigningKey,
}

impl Setup {
    /// With the PIN a receiver shows.
    pub fn new(pin: &str) -> Self {
        Self::start(pin, false)
    }

    /// For a session only, with the PIN everyone knows.
    pub fn transient() -> Self {
        Self::start(TRANSIENT_PIN, true)
    }

    /// For a session only, with the receiver's password as the PIN, as an
    /// AirPlay 2 receiver with a password takes.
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

    /// What a receiver turning the PIN down means: a wrong password is
    /// asked for again.
    fn wrong(&self) -> Error {
        if self.password {
            Error::NeedsPassword
        } else {
            Error::pairing(WRONG_PIN)
        }
    }

    pub fn m1(&self) -> Vec<u8> {
        let tlv = Tlv::new().byte(Tag::Method, 0).byte(Tag::State, 1);
        let tlv = if self.transient {
            tlv.byte(Tag::Flags, TRANSIENT)
        } else {
            tlv
        };
        tlv.encode()
    }

    /// Our public key and proof, from the receiver's salt and public key.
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

    /// The session's secret, once the receiver has proven it knows it.
    pub fn m4(&mut self, m4: &[u8]) -> Result<Vec<u8>> {
        let m4 = received(m4, 4, self.wrong())?;
        let session = self.session()?;
        if !proves(m4.need(Tag::Proof)?, &session.server_proof) {
            return Err(Error::pairing("the receiver's proof doesn't match"));
        }
        Ok(session.key.clone())
    }

    /// Who we are, sealed: our id and long-term key, signed.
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

    /// The receiver's id and long-term key, checked against its signature.
    pub fn m6(&self, m6: &[u8]) -> Result<Credentials> {
        let m6 = received(m6, 6, Error::pairing(WRONG_PIN))?;
        let inner = crypto::open(
            &self.encrypt_key()?,
            message_nonce("PS-Msg06"),
            &[],
            m6.need(Tag::EncryptedData)?,
        )?;
        let inner = Tlv::decode(&inner)?;
        let receiver = inner.need(Tag::Identifier)?;
        let receiver_key = key32(inner.need(Tag::PublicKey)?)?;
        let x = crypto::derive(
            &self.session()?.key,
            "Pair-Setup-Accessory-Sign-Salt",
            "Pair-Setup-Accessory-Sign-Info",
        );
        verify(
            &receiver_key,
            &[&x[..], receiver, &receiver_key].concat(),
            inner.need(Tag::Signature)?,
        )?;
        Ok(Credentials::paired(Paired {
            id: self.id.clone(),
            secret: self.signing.to_bytes(),
            receiver: String::from_utf8_lossy(receiver).into_owned(),
            receiver_key,
        }))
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

/// Pair-verify, from our side: M1 and M3 out, M2 and M4 in.
pub struct Verify {
    credentials: Paired,
    secret: StaticSecret,
    public: PublicKey,
    shared: Option<[u8; 32]>,
}

impl Verify {
    pub(crate) fn new(credentials: &Paired) -> Self {
        let secret = StaticSecret::from(rand::random::<[u8; 32]>());
        Self {
            credentials: credentials.clone(),
            public: PublicKey::from(&secret),
            secret,
            shared: None,
        }
    }

    pub fn m1(&self) -> Vec<u8> {
        Tlv::new()
            .byte(Tag::State, 1)
            .with(Tag::PublicKey, self.public.as_bytes())
            .encode()
    }

    /// Checks it is the receiver paired with, and says who we are.
    pub fn m3(&mut self, m2: &[u8]) -> Result<Vec<u8>> {
        let m2 = received(m2, 2, Error::forgotten(FORGOTTEN))?;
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
        let receiver = inner.need(Tag::Identifier)?;
        if receiver != self.credentials.receiver.as_bytes() {
            return Err(Error::forgotten("it isn't the receiver paired with"));
        }
        // Signed with another key, it's another receiver by the same name,
        // as one reset is.
        verify(
            &self.credentials.receiver_key,
            &[&theirs[..], receiver, self.public.as_bytes()].concat(),
            inner.need(Tag::Signature)?,
        )
        .map_err(|err| match err {
            Error::Pairing(why) => Error::Forgotten(why),
            err => err,
        })?;

        let signing = SigningKey::from_bytes(&self.credentials.secret);
        let id = self.credentials.id.as_bytes();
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

    /// The session's secret, once the receiver has taken who we are.
    pub fn m4(&self, m4: &[u8]) -> Result<[u8; 32]> {
        received(m4, 4, Error::forgotten(FORGOTTEN))?;
        self.shared
            .ok_or_else(|| Error::protocol("pairing steps out of order"))
    }
}

/// The receiver's side.
#[cfg(any(test, feature = "receiver"))]
pub mod receiver {
    use super::*;

    /// A receiver's pairing: its identity, its PIN, the PIN it takes for a
    /// session only, and who it has paired.
    pub struct Accessory {
        pub id: String,
        signing: SigningKey,
        pin: String,
        transient_pin: String,
        paired: Vec<(Vec<u8>, [u8; 32])>,
        setup: Option<(srp::Server, bool)>,
        session: Option<srp::Session>,
        verify: Option<([u8; 32], [u8; 32], [u8; 32])>,
    }

    /// What a pairing message led to.
    pub enum Outcome {
        /// More to come.
        Going,
        /// A session's secret: transient pairing's, or pair-verify's.
        Secret(Vec<u8>),
    }

    impl Accessory {
        /// One known as `id`, with a key of its own and none paired.
        #[cfg(test)]
        pub fn new(id: &str, pin: &str) -> Self {
            Self::with(id, rand::random(), pin, Vec::new())
        }

        /// One known as `id`, signing with `key`, with `paired`: each
        /// sender's id and long-term public key, as kept.
        pub fn with(id: &str, key: [u8; 32], pin: &str, paired: Vec<(Vec<u8>, [u8; 32])>) -> Self {
            Self {
                id: id.to_owned(),
                signing: SigningKey::from_bytes(&key),
                pin: pin.to_owned(),
                transient_pin: TRANSIENT_PIN.to_owned(),
                paired,
                setup: None,
                session: None,
                verify: None,
            }
        }

        /// Its long-term public key.
        pub fn public_key(&self) -> [u8; 32] {
            self.signing.verifying_key().to_bytes()
        }

        /// The PIN it pairs with.
        pub fn pin(&self) -> &str {
            &self.pin
        }

        /// The senders paired with a PIN: each one's id and long-term
        /// public key, in the order they paired.
        pub fn pairings(&self) -> Vec<(Vec<u8>, [u8; 32])> {
            self.paired.clone()
        }

        /// Forget the sender `id`, which must pair again.
        pub fn forget(&mut self, id: &[u8]) {
            self.paired.retain(|(paired, _)| paired != id);
        }

        /// Pair with `pin` from now on, as a TV that shows another does.
        pub fn set_pin(&mut self, pin: &str) {
            pin.clone_into(&mut self.pin);
        }

        /// Take `password`, not the PIN everyone knows, for a session only,
        /// as an AirPlay 2 receiver with a password does.
        pub fn set_password(&mut self, password: &str) {
            password.clone_into(&mut self.transient_pin);
        }

        /// The ids of the senders paired with a PIN.
        #[cfg(test)]
        pub fn paired(&self) -> Vec<String> {
            self.paired
                .iter()
                .map(|(id, _)| String::from_utf8_lossy(id).into_owned())
                .collect()
        }

        fn refuse(state: u8, code: u8) -> Vec<u8> {
            Tlv::new()
                .byte(Tag::State, state)
                .byte(Tag::Error, code)
                .encode()
        }

        /// The answer to a pair-setup message.
        pub fn setup(&mut self, message: &[u8]) -> Result<(Vec<u8>, Outcome)> {
            let tlv = Tlv::decode(message)?;
            match tlv.state() {
                Some(1) => self.setup_m1(&tlv),
                Some(3) => self.setup_m3(&tlv),
                Some(5) => self.setup_m5(&tlv),
                state => Err(Error::protocol(format!("pair-setup step {state:?}"))),
            }
        }

        /// M2, for M1: the salt and public key for a PIN, or for the
        /// transient one.
        fn setup_m1(&mut self, tlv: &Tlv) -> Result<(Vec<u8>, Outcome)> {
            let transient = tlv
                .get(Tag::Flags)
                .and_then(|flags| flags.first())
                .is_some_and(|flags| flags & TRANSIENT != 0);
            let pin = if transient {
                &self.transient_pin
            } else {
                &self.pin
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
            self.setup = Some((server, transient));
            Ok((reply, Outcome::Going))
        }

        /// M4, for M3: proof that the sender knows the PIN; a transient
        /// pairing's secret is ready then.
        fn setup_m3(&mut self, tlv: &Tlv) -> Result<(Vec<u8>, Outcome)> {
            let (server, transient) = self
                .setup
                .as_ref()
                .ok_or_else(|| Error::protocol("M3 before M1"))?;
            let session = server.session::<Sha512>(USERNAME, tlv.need(Tag::PublicKey)?)?;
            if !proves(tlv.need(Tag::Proof)?, &session.proof) {
                return Ok((Self::refuse(4, 2), Outcome::Going));
            }
            let reply = Tlv::new()
                .byte(Tag::State, 4)
                .with(Tag::Proof, &session.server_proof)
                .encode();
            let outcome = if *transient {
                Outcome::Secret(session.key.clone())
            } else {
                Outcome::Going
            };
            self.session = Some(session);
            Ok((reply, outcome))
        }

        /// M6, for M5: the sender's long-term key taken, and ours.
        fn setup_m5(&mut self, tlv: &Tlv) -> Result<(Vec<u8>, Outcome)> {
            let key = &self
                .session
                .as_ref()
                .ok_or_else(|| Error::protocol("M5 before M3"))?
                .key;
            let encrypt = crypto::derive(key, "Pair-Setup-Encrypt-Salt", "Pair-Setup-Encrypt-Info");
            let inner = Tlv::decode(&crypto::open(
                &encrypt,
                message_nonce("PS-Msg05"),
                &[],
                tlv.need(Tag::EncryptedData)?,
            )?)?;
            let id = inner.need(Tag::Identifier)?;
            let public = key32(inner.need(Tag::PublicKey)?)?;
            let x = crypto::derive(
                key,
                "Pair-Setup-Controller-Sign-Salt",
                "Pair-Setup-Controller-Sign-Info",
            );
            if verify(
                &public,
                &[&x[..], id, &public].concat(),
                inner.need(Tag::Signature)?,
            )
            .is_err()
            {
                return Ok((Self::refuse(6, 2), Outcome::Going));
            }
            self.paired.push((id.to_vec(), public));

            let x = crypto::derive(
                key,
                "Pair-Setup-Accessory-Sign-Salt",
                "Pair-Setup-Accessory-Sign-Info",
            );
            let ours = self.signing.verifying_key().to_bytes();
            let signature = self
                .signing
                .sign(&[&x[..], self.id.as_bytes(), &ours].concat());
            let inner = Tlv::new()
                .with(Tag::Identifier, self.id.as_bytes())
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
            Ok((reply, Outcome::Going))
        }

        /// The answer to a pair-verify message.
        pub fn verify(&mut self, message: &[u8]) -> Result<(Vec<u8>, Outcome)> {
            let tlv = Tlv::decode(message)?;
            match tlv.state() {
                Some(1) => {
                    let theirs = key32(tlv.need(Tag::PublicKey)?)?;
                    let secret = StaticSecret::from(rand::random::<[u8; 32]>());
                    let ours = PublicKey::from(&secret).to_bytes();
                    let shared = secret.diffie_hellman(&PublicKey::from(theirs)).to_bytes();
                    let signature = self
                        .signing
                        .sign(&[&ours[..], self.id.as_bytes(), &theirs].concat());
                    let inner = Tlv::new()
                        .with(Tag::Identifier, self.id.as_bytes())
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
                    self.verify = Some((ours, theirs, shared));
                    Ok((reply, Outcome::Going))
                }
                Some(3) => {
                    let (ours, theirs, shared) =
                        self.verify.ok_or_else(|| Error::protocol("M3 before M1"))?;
                    let key = crypto::derive(
                        &shared,
                        "Pair-Verify-Encrypt-Salt",
                        "Pair-Verify-Encrypt-Info",
                    );
                    let inner = Tlv::decode(&crypto::open(
                        &key,
                        message_nonce("PV-Msg03"),
                        &[],
                        tlv.need(Tag::EncryptedData)?,
                    )?)?;
                    let id = inner.need(Tag::Identifier)?;
                    let known = self
                        .paired
                        .iter()
                        .find(|(paired, _)| paired == id)
                        .map(|(_, key)| *key);
                    let proven = known.is_some_and(|public| {
                        verify(
                            &public,
                            &[&theirs[..], id, &ours].concat(),
                            inner.need(Tag::Signature).unwrap_or_default(),
                        )
                        .is_ok()
                    });
                    if !proven {
                        return Ok((Self::refuse(4, 2), Outcome::Going));
                    }
                    let reply = Tlv::new().byte(Tag::State, 4).encode();
                    Ok((reply, Outcome::Secret(shared.to_vec())))
                }
                state => Err(Error::protocol(format!("pair-verify step {state:?}"))),
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/pairing.rs"]
mod tests;
