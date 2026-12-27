//! The encryption that pairing and the encrypted connection share.
//!
//! Keys come from HKDF with SHA-512. Data is encrypted with ChaCha20-Poly1305.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use hkdf::Hkdf;
use sha2::Sha512;

use crate::error::{Error, Result};

/// Derives a key of 32 bytes from `secret`, with HKDF and SHA-512.
pub fn derive(secret: &[u8], salt: &str, info: &str) -> [u8; 32] {
    let mut key = [0; 32];
    Hkdf::<Sha512>::new(Some(salt.as_bytes()), secret)
        .expand(info.as_bytes(), &mut key)
        .expect("32 bytes is a length HKDF gives");
    key
}

/// The 12-byte nonce: four zeros, then the 8 bytes.
fn nonce(eight: [u8; 8]) -> [u8; 12] {
    let mut nonce = [0; 12];
    nonce[4..].copy_from_slice(&eight);
    nonce
}

/// Converts the name of a pairing message, such as `PS-Msg05`, into a nonce.
///
/// # Panics
///
/// Panics if `name` does not have exactly 8 bytes.
pub fn message_nonce(name: &str) -> [u8; 8] {
    name.as_bytes().try_into().expect("an 8-byte message name")
}

/// Returns the nonce of frame number `n`.
pub fn counter_nonce(n: u64) -> [u8; 8] {
    n.to_le_bytes()
}

/// Encrypts `plain`, and returns the result with an authentication tag of
/// 16 bytes at the end.
///
/// The `aad` is additional data that is authenticated but not encrypted.
/// Never use the same key and nonce for two messages.
///
/// # Panics
///
/// Panics if `plain` is longer than ChaCha20-Poly1305 supports, which is
/// about 256 GB.
pub fn seal(key: &[u8; 32], nonce8: [u8; 8], aad: &[u8], plain: &[u8]) -> Vec<u8> {
    ChaCha20Poly1305::new(Key::from_slice(key))
        .encrypt(
            Nonce::from_slice(&nonce(nonce8)),
            Payload { msg: plain, aad },
        )
        .expect("sealing doesn't fail")
}

/// Decrypts data from [`seal`].
///
/// # Errors
///
/// Returns an error if the key, the nonce, the `aad` or the data is not the
/// same as in [`seal`].
pub fn open(key: &[u8; 32], nonce8: [u8; 8], aad: &[u8], sealed: &[u8]) -> Result<Vec<u8>> {
    ChaCha20Poly1305::new(Key::from_slice(key))
        .decrypt(
            Nonce::from_slice(&nonce(nonce8)),
            Payload { msg: sealed, aad },
        )
        .map_err(|_| Error::protocol("a message that doesn't decrypt"))
}

#[cfg(test)]
#[path = "tests/crypto.rs"]
mod tests;
