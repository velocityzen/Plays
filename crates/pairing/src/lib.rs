//! Pairing, as HomeKit has it, from both sides. The controller types the
//! PIN the accessory shows: pair-setup with it leaves both with each
//! other's long-term Ed25519 key (`Setup`, `Accessory::setup`). Transient
//! pair-setup, with a PIN everyone knows or a password, only gives a
//! session. Pair-verify then proves both sides on each connection, for a
//! session's secret (`Verify`, `Accessory::verify`), and the connection
//! goes on sealed with keys from it (`channel`).
//!
//! Messages are TLV8 (`tlv8`); the PIN is proven with SRP-6a (`srp`)
//! without going over the wire. Nothing here does I/O: each side is handed
//! the other's messages and gives its answers.

#![forbid(unsafe_code)]

mod accessory;
pub mod channel;
mod controller;
pub mod crypto;
mod error;
pub mod hex;
pub mod srp;
pub mod tlv8;

use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use subtle::ConstantTimeEq;

pub use accessory::{Accessory, Controller, Identity, Outcome, Verifying};
pub use controller::{Paired, Setup, Verify};
pub use error::{Error, Result};

/// SRP's user name in pair-setup.
const USERNAME: &[u8] = b"Pair-Setup";

/// Asks for transient pairing, in pair-setup M1's flags.
const TRANSIENT: u8 = 0x10;

/// The error codes a pairing message carries.
mod code {
    /// The PIN, or a signature, didn't prove what it should.
    pub const AUTHENTICATION: u8 = 2;
    /// Not taking pairings now, as with no PIN shown.
    pub const UNAVAILABLE: u8 = 6;
}

/// Whether `proof` is the one `expected`, compared in the same time however
/// much of it is right, so how long it takes gives nothing away.
fn proves(proof: &[u8], expected: &[u8]) -> bool {
    proof.ct_eq(expected).into()
}

fn key32(bytes: &[u8]) -> Result<[u8; 32]> {
    bytes
        .try_into()
        .map_err(|_| Error::protocol("a key that isn't 32 bytes"))
}

/// Whether `signature` is `key`'s of `message`.
fn verify_signature(key: &[u8; 32], message: &[u8], signature: &[u8]) -> Result<()> {
    let signature: [u8; 64] = signature
        .try_into()
        .map_err(|_| Error::protocol("a signature that isn't 64 bytes"))?;
    VerifyingKey::from_bytes(key)
        .and_then(|key| key.verify(message, &Signature::from_bytes(&signature)))
        .map_err(|_| Error::pairing("its signature doesn't match"))
}
