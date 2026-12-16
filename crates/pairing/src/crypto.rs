//! What pairing and the channels it leads to share: keys from a secret,
//! and sealing with ChaCha20-Poly1305 under a nonce of 8 bytes.

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use hkdf::Hkdf;
use sha2::Sha512;

use crate::error::{Error, Result};

/// A 32-byte key from `secret`: HKDF with SHA-512.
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

/// A message's nonce, such as `PS-Msg05`.
pub fn message_nonce(name: &str) -> [u8; 8] {
    name.as_bytes().try_into().expect("an 8-byte message name")
}

/// The nonce of the `n`th frame.
pub fn counter_nonce(n: u64) -> [u8; 8] {
    n.to_le_bytes()
}

/// `plain`, sealed: the ciphertext, then the 16-byte tag.
pub fn seal(key: &[u8; 32], nonce8: [u8; 8], aad: &[u8], plain: &[u8]) -> Vec<u8> {
    ChaCha20Poly1305::new(Key::from_slice(key))
        .encrypt(
            Nonce::from_slice(&nonce(nonce8)),
            Payload { msg: plain, aad },
        )
        .expect("sealing doesn't fail")
}

/// What `seal` sealed with the same key, nonce and `aad`; nothing else
/// opens.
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
