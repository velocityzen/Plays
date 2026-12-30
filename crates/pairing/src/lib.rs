//! Pairs two devices with a PIN, in the same way as Apple HomeKit.
//!
//! One side is the accessory, which shows a PIN. The other side is the
//! controller, where the user types the PIN. The protocol has two parts:
//!
//! 1. In pair-setup, the controller proves that it knows the PIN. Both sides
//!    then store the long-term public key of the other. Use [`Setup`] for the
//!    controller and [`Accessory::setup`] for the accessory.
//! 2. In pair-verify, both sides prove at the start of each connection that
//!    they still have their keys. The result is a secret for this connection.
//!    Use [`Verify`] for the controller and [`Accessory::verify`] for the
//!    accessory.
//!
//! The secret gives the keys for a [`channel`], which encrypts the rest of the
//! connection.
//!
//! There is also a transient form of pair-setup. It uses a password or a PIN
//! that everyone knows, and it gives a secret for one connection without a
//! lasting pairing.
//!
//! This crate does no input or output. You pass in each message from the other
//! side, and you send the answer that you get back.
//!
//! # Examples
//!
//! Pair a controller with an accessory in the same process:
//!
//! ```
//! use pairing::{Accessory, Identity, Outcome, Setup};
//!
//! let mut accessory = Accessory::new(Identity::new("accessory"), Vec::new());
//! accessory.offer_pin("1234");
//!
//! let mut setup = Setup::new("1234");
//! let (m2, _) = accessory.setup(&setup.m1())?;
//! let (m4, _) = accessory.setup(&setup.m3(&m2)?)?;
//! setup.m4(&m4)?;
//! let (m6, outcome) = accessory.setup(&setup.m5()?)?;
//! let paired = setup.m6(&m6)?;
//!
//! assert!(matches!(outcome, Outcome::Paired(_)));
//! assert_eq!(paired.accessory, "accessory");
//! assert_eq!(accessory.paired()[0].id, paired.id);
//! # Ok::<(), pairing::Error>(())
//! ```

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

pub use accessory::{Accessory, Controller, Identity, Outcome, PinSetup, Verifying};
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
