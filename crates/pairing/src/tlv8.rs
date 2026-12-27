//! TLV8, the format of pairing messages.
//!
//! A message is a list of items. Each item has one byte for its type, one byte
//! for its length, and then its value. A value of more than 255 bytes is split
//! into several items of the same type.

use crate::error::{Error, Result};

/// The type of an item.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Tag {
    /// The pairing method.
    Method = 0x00,
    /// The id of the sender.
    Identifier = 0x01,
    /// The salt for SRP.
    Salt = 0x02,
    /// A public key.
    PublicKey = 0x03,
    /// A proof from SRP.
    Proof = 0x04,
    /// Encrypted data, which contains another message.
    EncryptedData = 0x05,
    /// The number of the message in the exchange.
    State = 0x06,
    /// An error code.
    Error = 0x07,
    /// A signature.
    Signature = 0x0A,
    /// Options for the pairing, such as transient pairing.
    Flags = 0x13,
    /// The name of the Plays that asks to pair. This type is an extension of
    /// Plays and is not part of the HomeKit protocol.
    Name = 0x80,
}

/// A pairing message, which is a list of items.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Tlv {
    items: Vec<(u8, Vec<u8>)>,
}

impl Tlv {
    /// Creates an empty message.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds an item, and returns the message.
    pub fn with(mut self, tag: Tag, value: impl AsRef<[u8]>) -> Self {
        self.items.push((tag as u8, value.as_ref().to_vec()));
        self
    }

    /// Adds an item with a value of one byte, and returns the message.
    pub fn byte(self, tag: Tag, value: u8) -> Self {
        self.with(tag, [value])
    }

    /// Returns the value of the first item of the type `tag`.
    pub fn get(&self, tag: Tag) -> Option<&[u8]> {
        self.items
            .iter()
            .find(|(found, _)| *found == tag as u8)
            .map(|(_, value)| value.as_slice())
    }

    /// Returns the value of an item that the message must have.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Protocol`] if the item is missing.
    pub fn need(&self, tag: Tag) -> Result<&[u8]> {
        self.get(tag)
            .ok_or_else(|| Error::protocol(format!("a pairing message without {tag:?}")))
    }

    /// Returns the number of the message in the exchange.
    pub fn state(&self) -> Option<u8> {
        self.get(Tag::State)
            .and_then(|value| value.first().copied())
    }

    /// Converts the message to bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for (i, (tag, value)) in self.items.iter().enumerate() {
            for piece in value.chunks(255) {
                bytes.push(*tag);
                bytes.push(piece.len() as u8);
                bytes.extend_from_slice(piece);
            }
            // An empty value is an empty piece. One of whole pieces ends
            // with an empty piece too when an item of its tag follows,
            // which would otherwise read as more of it.
            let next_of_its_tag = self.items.get(i + 1).is_some_and(|(next, _)| next == tag);
            if value.is_empty() || (value.len() % 255 == 0 && next_of_its_tag) {
                bytes.extend([*tag, 0]);
            }
        }
        bytes
    }

    /// Reads a message from bytes. An item with an unknown type is not an
    /// error.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Protocol`] if the bytes end inside an item.
    pub fn decode(mut bytes: &[u8]) -> Result<Self> {
        let mut tlv = Self::new();
        // Whether the item before was a full piece, so this one goes on it.
        let mut continues = false;
        while !bytes.is_empty() {
            let [tag, length, rest @ ..] = bytes else {
                return Err(Error::protocol("a pairing message cut short"));
            };
            let length = usize::from(*length);
            if rest.len() < length {
                return Err(Error::protocol("a pairing message cut short"));
            }
            let value = &rest[..length];
            match tlv.items.last_mut() {
                Some((last, so_far)) if continues && last == tag => so_far.extend_from_slice(value),
                _ => tlv.items.push((*tag, value.to_vec())),
            }
            continues = length == 255;
            bytes = &rest[length..];
        }
        Ok(tlv)
    }
}

#[cfg(test)]
#[path = "tests/tlv8_fuzz.rs"]
mod fuzz;
#[cfg(test)]
#[path = "tests/tlv8_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/tlv8.rs"]
mod tests;
