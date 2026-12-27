//! An encrypted connection, which starts when pairing is complete.
//!
//! The data is split into frames of up to 1024 bytes. A frame has a length of
//! two bytes (little-endian), then the encrypted data. The length is also
//! authenticated.
//!
//! Each direction has its own key and counts its frames. A frame that is
//! missing, repeated or out of order therefore fails to decrypt. An empty
//! frame is valid and contains no data.

use std::io::{self, Read, Write};

use crate::crypto::{self, counter_nonce};

/// Most plaintext a frame carries.
const FRAME: usize = 1024;
const TAG: usize = 16;

/// The two keys of an encrypted connection, as this side uses them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Keys {
    /// The key that encrypts the data that this side sends.
    pub write: [u8; 32],
    /// The key that decrypts the data that this side receives.
    pub read: [u8; 32],
}

impl Keys {
    /// Derives both keys from `secret` and `salt`. The strings `write` and
    /// `read` are the names of the two keys.
    pub fn derive(secret: &[u8], salt: &str, write: &str, read: &str) -> Self {
        Self {
            write: crypto::derive(secret, salt, write),
            read: crypto::derive(secret, salt, read),
        }
    }

    /// Derives the keys of the HomeKit control connection, for the controller.
    ///
    /// The accessory uses the same keys in the other direction. Call
    /// [`swapped`](Self::swapped) to get them.
    pub fn control(secret: &[u8]) -> Self {
        Self::derive(
            secret,
            "Control-Salt",
            "Control-Write-Encryption-Key",
            "Control-Read-Encryption-Key",
        )
    }

    /// Returns the keys of the other side.
    pub fn swapped(self) -> Self {
        Self {
            write: self.read,
            read: self.write,
        }
    }
}

struct Direction {
    key: [u8; 32],
    frames: u64,
}

impl Direction {
    fn next(&mut self) -> [u8; 8] {
        let nonce = counter_nonce(self.frames);
        self.frames += 1;
        nonce
    }
}

/// A stream that encrypts everything that you write, and decrypts everything
/// that you read.
pub struct Sealed<S> {
    stream: S,
    write: Direction,
    read: Direction,
    /// Opened but not yet read.
    plain: Vec<u8>,
    at: usize,
}

impl<S> Sealed<S> {
    /// Wraps `stream`, and encrypts it with `keys`.
    pub fn new(stream: S, keys: Keys) -> Self {
        Self {
            stream,
            write: Direction {
                key: keys.write,
                frames: 0,
            },
            read: Direction {
                key: keys.read,
                frames: 0,
            },
            plain: Vec::new(),
            at: 0,
        }
    }

    /// Returns the wrapped stream.
    pub fn get_ref(&self) -> &S {
        &self.stream
    }

    /// Returns the wrapped stream for changes. Do not read from it or write to
    /// it directly, because this breaks the encryption.
    pub fn get_mut(&mut self) -> &mut S {
        &mut self.stream
    }
}

impl<S: Read> Sealed<S> {
    /// The next frame's plaintext, which can be empty; none at the end of
    /// the stream.
    fn frame(&mut self) -> io::Result<Option<Vec<u8>>> {
        let mut length = [0; 2];
        match self.stream.read(&mut length[..1])? {
            0 => return Ok(None),
            _ => self.stream.read_exact(&mut length[1..])?,
        }
        let mut sealed = vec![0; usize::from(u16::from_le_bytes(length)) + TAG];
        self.stream.read_exact(&mut sealed)?;
        let nonce = self.read.next();
        crypto::open(&self.read.key, nonce, &length, &sealed)
            .map(Some)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))
    }
}

impl<S: Read> Read for Sealed<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while self.at == self.plain.len() {
            let Some(frame) = self.frame()? else {
                return Ok(0);
            };
            self.plain = frame;
            self.at = 0;
        }
        let n = buf.len().min(self.plain.len() - self.at);
        buf[..n].copy_from_slice(&self.plain[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

impl<S: Write> Write for Sealed<S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let mut out = Vec::with_capacity(buf.len() + buf.len().div_ceil(FRAME) * (2 + TAG));
        for chunk in buf.chunks(FRAME) {
            let length = (chunk.len() as u16).to_le_bytes();
            let nonce = self.write.next();
            out.extend_from_slice(&length);
            out.extend(crypto::seal(&self.write.key, nonce, &length, chunk));
        }
        self.stream.write_all(&out)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

#[cfg(test)]
#[path = "tests/channel.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/channel_properties.rs"]
mod properties;
