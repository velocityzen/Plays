//! The cryptography of AirPlay 1: AES-128 in CBC mode, and base64. The
//! encryption of AirPlay 2 is in the `pairing` crate.

use aes::Aes128;
use aes::cipher::{BlockEncrypt, KeyInit};

pub use pairing::crypto::seal;

/// The size of an AES block, in bytes.
pub const BLOCK: usize = 16;

/// Encrypts the whole blocks of `data` in place, with AES-128 in CBC mode.
///
/// The bytes after the last whole block do not change, as AirPlay 1 requires.
pub fn cbc_encrypt(key: &[u8; BLOCK], iv: &[u8; BLOCK], data: &mut [u8]) {
    let aes = Aes128::new(key.into());
    let mut previous = *iv;
    for block in data.as_chunks_mut::<BLOCK>().0 {
        for (byte, previous) in block.iter_mut().zip(previous) {
            *byte ^= previous;
        }
        aes.encrypt_block(block.into());
        previous = *block;
    }
}

/// Decrypts in place what [`cbc_encrypt`] encrypted.
#[cfg(any(test, feature = "receiver"))]
pub fn cbc_decrypt(key: &[u8; BLOCK], iv: &[u8; BLOCK], data: &mut [u8]) {
    use aes::cipher::BlockDecrypt;
    let aes = Aes128::new(key.into());
    let mut previous = *iv;
    for block in data.as_chunks_mut::<BLOCK>().0 {
        let cipher = *block;
        aes.decrypt_block(block.into());
        for (byte, previous) in block.iter_mut().zip(previous) {
            *byte ^= previous;
        }
        previous = cipher;
    }
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encodes `bytes` as base64 without padding.
pub fn base64(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let number = chunk.iter().enumerate().fold(0u32, |number, (i, &byte)| {
            number | u32::from(byte) << (16 - 8 * i)
        });
        for i in 0..=chunk.len() {
            text.push(BASE64[(number >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    text
}

/// Decodes base64 text, with or without padding. Returns `None` if the text is
/// not valid.
#[cfg(any(test, feature = "receiver"))]
pub fn unbase64(text: &str) -> Option<Vec<u8>> {
    let digits = text
        .trim_end_matches('=')
        .bytes()
        .map(|digit| BASE64.iter().position(|&each| each == digit))
        .collect::<Option<Vec<_>>>()?;
    if digits.len() % 4 == 1 {
        return None;
    }
    let mut bytes = Vec::with_capacity(digits.len() * 3 / 4);
    for chunk in digits.chunks(4) {
        let number = chunk.iter().enumerate().fold(0u32, |number, (i, &digit)| {
            number | (digit as u32) << (18 - 6 * i)
        });
        for i in 0..chunk.len() - 1 {
            bytes.push((number >> (16 - 8 * i)) as u8);
        }
    }
    Some(bytes)
}

#[cfg(test)]
#[path = "tests/crypto.rs"]
mod tests;
