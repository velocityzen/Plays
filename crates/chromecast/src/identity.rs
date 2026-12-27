//! The lasting identity of a device.
//!
//! A device replaces its TLS certificate after some days, so the certificate
//! alone cannot identify it for long. For this reason, the crate asks the
//! device for its permanent certificate, with the `DEVICE_AUTH` messages. The
//! device signs a random number and its current TLS certificate with the
//! permanent key. Another device cannot create this signature.
//!
//! A device that proves nothing is identified by its TLS certificate. The
//! crate does not test whether Google signed the permanent certificate.

use std::io;
use std::time::Duration;

use network::clock::Clock;
use prost::Message as _;
use rustls::pki_types::CertificateDer;
use webpki::EndEntityCert;
use webpki::ring::RSA_PKCS1_2048_8192_SHA256;

use crate::channel::{Channel, Fingerprint, Incoming, provider};
use crate::error::{Error, Result};
use crate::proto::{CastMessage, DEVICE_AUTH, PLATFORM, SENDER};

/// How long a device has to prove which it is.
const PROOF_TIMEOUT: Duration = Duration::from_secs(5);
/// How long the number is that it signs.
const NONCE: usize = 16;
/// `HashAlgorithm`'s SHA256: SHA1, which it is where none's said, isn't
/// taken.
const SHA256: i32 = 1;

/// Chromium's `DeviceAuthMessage` (from `cast_channel.proto`).
#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct DeviceAuth {
    #[prost(message, optional, tag = "1")]
    pub challenge: Option<Challenge>,
    #[prost(message, optional, tag = "2")]
    pub response: Option<Response>,
    #[prost(message, optional, tag = "3")]
    pub error: Option<Failure>,
}

/// `AuthChallenge`: what the sender has it sign.
#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct Challenge {
    #[prost(bytes = "vec", optional, tag = "2")]
    pub nonce: Option<Vec<u8>>,
    #[prost(int32, optional, tag = "3")]
    pub hash: Option<i32>,
}

/// `AuthResponse`, but for the certificates between its own and Google's.
#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct Response {
    #[prost(bytes = "vec", required, tag = "1")]
    pub signature: Vec<u8>,
    #[prost(bytes = "vec", required, tag = "2")]
    pub certificate: Vec<u8>,
    #[prost(bytes = "vec", optional, tag = "5")]
    pub nonce: Option<Vec<u8>>,
    #[prost(int32, optional, tag = "6")]
    pub hash: Option<i32>,
}

/// `AuthError`.
#[derive(Clone, PartialEq, prost::Message)]
pub(crate) struct Failure {
    #[prost(int32, required, tag = "1")]
    pub kind: i32,
}

/// What the device over `channel` is known by, which shows `certificate`:
/// the key it proves it has, or that certificate, where it proves none in
/// time, by `clock`. The device `known` is that one or shows what that one
/// showed, or it's `CertificateChanged`.
pub(crate) fn of(
    channel: &Channel,
    incoming: &mut Incoming,
    certificate: &CertificateDer<'_>,
    known: Option<Fingerprint>,
    clock: &Clock,
) -> Result<Fingerprint> {
    let shown = Fingerprint::of(certificate);
    let proven = prove(channel, incoming, certificate, clock)?;
    match known {
        Some(known) if known != shown && Some(known) != proven => Err(Error::CertificateChanged),
        _ => Ok(proven.unwrap_or(shown)),
    }
}

/// Have the device prove the key it has, if it can.
fn prove(
    channel: &Channel,
    incoming: &mut Incoming,
    certificate: &CertificateDer<'_>,
    clock: &Clock,
) -> io::Result<Option<Fingerprint>> {
    let mut nonce = [0; NONCE];
    (provider().secure_random.fill(&mut nonce)).map_err(|_| io::Error::other("nothing random"))?;
    let challenge = DeviceAuth {
        challenge: Some(Challenge {
            nonce: Some(nonce.to_vec()),
            hash: Some(SHA256),
        }),
        ..DeviceAuth::default()
    };
    channel.send(&message(SENDER, PLATFORM, &challenge))?;
    let answer = match incoming.within(PROOF_TIMEOUT, clock, |it| it.namespace == DEVICE_AUTH) {
        Ok(Some(answer)) => answer,
        Ok(None) => return Err(io::ErrorKind::UnexpectedEof.into()),
        Err(err) if is_late(&err) => {
            log::info!("chromecast: the device didn't say which it is in time");
            return Ok(None);
        }
        Err(err) => return Err(err),
    };
    let proven = read(&answer)
        .response
        .ok_or_else(|| "it has none".to_owned())
        .and_then(|response| proven(&response, &nonce, certificate));
    Ok(proven
        .inspect_err(|err| log::info!("chromecast: the device didn't prove which it is: {err}"))
        .ok())
}

fn is_late(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
    )
}

/// The key `response` proves the device has that was sent `nonce` and shows
/// `certificate`, or why it proves none.
fn proven(
    response: &Response,
    nonce: &[u8],
    certificate: &[u8],
) -> std::result::Result<Fingerprint, String> {
    if response.nonce() != nonce {
        return Err("it signed another number".into());
    }
    if response.hash() != SHA256 {
        return Err("it signed no SHA-256".into());
    }
    let own = CertificateDer::from(response.certificate.as_slice());
    let own = EndEntityCert::try_from(&own).map_err(|err| format!("its certificate: {err}"))?;
    own.verify_signature(
        RSA_PKCS1_2048_8192_SHA256,
        &[nonce, certificate].concat(),
        &response.signature,
    )
    .map_err(|err| format!("its signature: {err}"))?;
    Ok(Fingerprint::of(&own.subject_public_key_info()))
}

fn message(from: &str, to: &str, auth: &DeviceAuth) -> CastMessage {
    CastMessage::binary(from, to, DEVICE_AUTH, auth.encode_to_vec())
}

/// What `message` says, nothing where it can't be read.
fn read(message: &CastMessage) -> DeviceAuth {
    DeviceAuth::decode(message.payload_binary.as_deref().unwrap_or_default()).unwrap_or_default()
}

/// The permanent certificate and key of a device, which prove its identity.
#[cfg(any(test, feature = "receiver"))]
#[derive(Clone, Debug)]
pub struct Identity {
    certificate: CertificateDer<'static>,
    key: std::sync::Arc<dyn rustls::sign::SigningKey>,
}

#[cfg(any(test, feature = "receiver"))]
impl Identity {
    /// Creates an identity from an RSA `key` in PKCS #8 DER format. The key
    /// signs its own certificate.
    ///
    /// # Errors
    ///
    /// Returns an error if the key cannot be read, or if the certificate
    /// cannot be created.
    pub fn new(key: &[u8]) -> io::Result<Self> {
        use rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};

        let key = PrivatePkcs8KeyDer::from(key.to_vec());
        let pair = rcgen::KeyPair::from_pkcs8_der_and_sign_algo(&key, &rcgen::PKCS_RSA_SHA256)
            .map_err(io::Error::other)?;
        let made = rcgen::CertificateParams::default()
            .self_signed(&pair)
            .map_err(io::Error::other)?;
        let key = (provider().key_provider)
            .load_private_key(PrivateKeyDer::Pkcs8(key))
            .map_err(io::Error::other)?;
        Ok(Self {
            certificate: made.der().clone(),
            key,
        })
    }

    /// What `challenge` asks for, for a device that shows `certificate`:
    /// none where it isn't one this can answer.
    fn answer(&self, challenge: &Challenge, certificate: &[u8]) -> Option<Response> {
        if challenge.hash() != SHA256 {
            return None;
        }
        let signer = (self.key).choose_scheme(&[rustls::SignatureScheme::RSA_PKCS1_SHA256])?;
        let signature = signer
            .sign(&[challenge.nonce(), certificate].concat())
            .ok()?;
        Some(Response {
            signature,
            certificate: self.certificate.to_vec(),
            nonce: challenge.nonce.clone(),
            hash: Some(SHA256),
        })
    }
}

/// What a device with `identity`, or none, that shows `certificate` says to
/// `asked`: nothing to what's no challenge.
#[cfg(any(test, feature = "receiver"))]
pub(crate) fn answer(
    asked: &CastMessage,
    identity: Option<&Identity>,
    certificate: &[u8],
) -> Option<CastMessage> {
    /// `ErrorType`'s INTERNAL_ERROR.
    const NONE: i32 = 0;

    let challenge = read(asked).challenge?;
    let response = identity.and_then(|identity| identity.answer(&challenge, certificate));
    let answer = DeviceAuth {
        challenge: None,
        error: response.is_none().then_some(Failure { kind: NONE }),
        response,
    };
    Some(message(&asked.destination_id, &asked.source_id, &answer))
}

#[cfg(test)]
#[path = "tests/identity_fuzz.rs"]
mod fuzz;
#[cfg(test)]
#[path = "tests/identity.rs"]
mod tests;
