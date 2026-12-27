//! The format of the data on a connection.
//!
//! At first, a connection carries plain frames with pairing messages. A frame
//! has one byte for its kind, two bytes for its length (big-endian), and then
//! the message. After pair-verify, the connection is encrypted and carries
//! lines of JSON. See [`pairing::channel`].

use std::io::{self, Read, Write};

use pairing::channel::Keys;
use serde::Serialize;

/// The longest pairing message.
pub(crate) const MAX_FRAME: usize = 4096;
/// The maximum length of a line, in bytes, without the line break. A longer
/// line ends the connection.
pub const MAX_LINE: usize = 64 * 1024;

/// Which pairing a plain frame is of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kind {
    Setup,
    Verify,
}

impl Kind {
    const fn byte(self) -> u8 {
        match self {
            Self::Setup => b'S',
            Self::Verify => b'V',
        }
    }

    fn of(byte: u8) -> Option<Self> {
        [Self::Setup, Self::Verify]
            .into_iter()
            .find(|kind| kind.byte() == byte)
    }
}

pub(crate) fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

pub(crate) fn write_frame(stream: &mut impl Write, kind: Kind, message: &[u8]) -> io::Result<()> {
    if message.len() > MAX_FRAME {
        return Err(invalid("a pairing message too long"));
    }
    let mut frame = Vec::with_capacity(3 + message.len());
    frame.push(kind.byte());
    frame.extend((message.len() as u16).to_be_bytes());
    frame.extend(message);
    stream.write_all(&frame)
}

/// The next frame: `None` where the connection ends before it.
pub(crate) fn read_frame(stream: &mut impl Read) -> io::Result<Option<(Kind, Vec<u8>)>> {
    let mut head = [0; 3];
    if stream.read(&mut head[..1])? == 0 {
        return Ok(None);
    }
    stream.read_exact(&mut head[1..])?;
    let kind = Kind::of(head[0]).ok_or_else(|| invalid("not a pairing message"))?;
    let length = usize::from(u16::from_be_bytes([head[1], head[2]]));
    if length > MAX_FRAME {
        return Err(invalid("a pairing message too long"));
    }
    let mut message = vec![0; length];
    stream.read_exact(&mut message)?;
    Ok(Some((kind, message)))
}

/// The next frame, which is to be of `kind`.
pub(crate) fn expect(stream: &mut impl Read, kind: Kind) -> io::Result<Vec<u8>> {
    match read_frame(stream)? {
        Some((read, message)) if read == kind => Ok(message),
        Some(_) => Err(invalid("another pairing's message")),
        None => Err(io::ErrorKind::UnexpectedEof.into()),
    }
}

/// The sender's keys for the sealed connection, from pair-verify's
/// secret; the receiver's are these swapped.
pub(crate) fn keys(secret: &[u8]) -> Keys {
    Keys::derive(
        secret,
        "Plays-Control-Salt",
        "Plays-Sender-Key",
        "Plays-Receiver-Key",
    )
}

/// Lines read, each at most `MAX_LINE` bytes before its line break.
pub(crate) struct Lines<R> {
    reader: R,
    buffer: Vec<u8>,
    /// How much of `buffer` has no line break.
    scanned: usize,
}

impl<R: Read> Lines<R> {
    pub fn new(reader: R) -> Self {
        Self {
            reader,
            buffer: Vec::new(),
            scanned: 0,
        }
    }

    /// The next line, without its line break: `None` at the end of the
    /// connection. One too long, or cut short by the end, is an error.
    pub fn next(&mut self) -> io::Result<Option<Vec<u8>>> {
        loop {
            if let Some(at) = self.buffer[self.scanned..].iter().position(|&b| b == b'\n') {
                let end = self.scanned + at;
                if end > MAX_LINE {
                    return Err(invalid("a line too long"));
                }
                let mut line: Vec<u8> = self.buffer.drain(..=end).collect();
                line.pop();
                self.scanned = 0;
                return Ok(Some(line));
            }
            self.scanned = self.buffer.len();
            if self.scanned > MAX_LINE {
                return Err(invalid("a line too long"));
            }
            let mut chunk = [0; 4096];
            let read = self.reader.read(&mut chunk)?;
            if read == 0 {
                return if self.buffer.is_empty() {
                    Ok(None)
                } else {
                    Err(io::ErrorKind::UnexpectedEof.into())
                };
            }
            self.buffer.extend_from_slice(&chunk[..read]);
        }
    }
}

/// Write `value` as a line of JSON.
pub(crate) fn write_line(writer: &mut impl Write, value: &impl Serialize) -> io::Result<()> {
    writer.write_all(&line(value)?)
}

/// `value` as a line of JSON.
pub(crate) fn line(value: &impl Serialize) -> io::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    Ok(line)
}

#[cfg(test)]
#[path = "tests/wire_fuzz.rs"]
mod fuzz;
#[cfg(test)]
#[path = "tests/wire.rs"]
mod tests;
