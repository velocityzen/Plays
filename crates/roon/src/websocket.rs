//! The part of the WebSocket protocol (RFC 6455) that the connection to a
//! server needs.
//!
//! It contains the handshake that changes an HTTP connection into a WebSocket,
//! and the frames that carry messages. The size of a received message has a
//! limit. Reading a frame can stop at any byte and continue later, so it also
//! works with a connection that never waits.

use std::io::{self, Read, Write};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use network::http::{Message as Http, Reader};
use sha1::{Digest as _, Sha1};

/// What a server adds to a key to answer it.
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// The most of a message taken: a server with many zones says all of them
/// in a few hundred kilobytes.
const MAX_MESSAGE: usize = 8 * 1024 * 1024;
/// The most a control frame carries.
const MAX_CONTROL: usize = 125;
/// How much is read at a time.
const READ: usize = 16 * 1024;

const CONTINUATION: u8 = 0x0;
const TEXT: u8 = 0x1;
const BINARY: u8 = 0x2;
const CLOSE: u8 = 0x8;
const PING: u8 = 0x9;
const PONG: u8 = 0xa;

/// Which end of the connection: a client's frames are masked, a server's
/// aren't.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum End {
    Client,
    #[cfg(any(test, feature = "fake"))]
    Server,
}

/// What comes: a whole message, or word from the other end.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Incoming {
    Message(Vec<u8>),
    Ping(Vec<u8>),
    Close,
}

/// What's sent.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Outgoing<'a> {
    Message(&'a [u8]),
    Pong(&'a [u8]),
    Close,
    #[cfg(any(test, feature = "fake"))]
    Ping(&'a [u8]),
}

/// The answer to `key`.
fn answer(key: &str) -> String {
    let digest = Sha1::new().chain_update(key).chain_update(GUID).finalize();
    BASE64.encode(digest)
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("a WebSocket: {what}"))
}

/// Whether `message` agrees to go on as a WebSocket.
fn upgrades(message: &Http) -> bool {
    message
        .header("Upgrade")
        .is_some_and(|to| to.eq_ignore_ascii_case("websocket"))
}

/// Ask for a WebSocket at `path` of `host` over `stream`: its frames, once
/// it's given.
pub(crate) fn connect<S: Read + Write>(
    mut stream: S,
    host: &str,
    path: &str,
) -> io::Result<Frames> {
    let key = BASE64.encode(rand::random::<[u8; 16]>());
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    )?;
    stream.flush()?;
    let mut reader = Reader::default();
    let said = reader
        .read(&mut stream, false)?
        .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
    if said.head.status() != Some(101) || !upgrades(&said) {
        return Err(invalid(&format!("refused: {}", said.head.start)));
    }
    if said.header("Sec-WebSocket-Accept") != Some(answer(&key).as_str()) {
        return Err(invalid("another key's answer"));
    }
    Ok(Frames::new(End::Client, reader.left()))
}

/// Give what connected over `stream` the WebSocket it asks for.
#[cfg(any(test, feature = "fake"))]
pub(crate) fn accept<S: Read + Write>(mut stream: S) -> io::Result<Frames> {
    let mut reader = Reader::default();
    let asked = reader
        .read(&mut stream, false)?
        .ok_or_else(|| io::Error::from(io::ErrorKind::UnexpectedEof))?;
    let key = asked
        .header("Sec-WebSocket-Key")
        .filter(|_| upgrades(&asked))
        .ok_or_else(|| invalid("none asked for"))?;
    let accept = answer(key);
    write!(
        stream,
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
         Sec-WebSocket-Accept: {accept}\r\n\r\n"
    )?;
    stream.flush()?;
    Ok(Frames::new(End::Server, reader.left()))
}

/// `what` as a frame, from `end`.
pub(crate) fn frame(end: End, what: Outgoing<'_>) -> Vec<u8> {
    let (kind, payload) = match what {
        Outgoing::Message(message) => (BINARY, message),
        Outgoing::Pong(payload) => (PONG, &payload[..payload.len().min(MAX_CONTROL)]),
        Outgoing::Close => (CLOSE, &[][..]),
        #[cfg(any(test, feature = "fake"))]
        Outgoing::Ping(payload) => (PING, payload),
    };
    let mask = (end == End::Client).then(rand::random::<[u8; 4]>);
    framed(true, kind, mask, payload)
}

/// A frame of `kind`, the last of its message where `last`, its payload
/// masked where there's a `mask`.
fn framed(last: bool, kind: u8, mask: Option<[u8; 4]>, payload: &[u8]) -> Vec<u8> {
    let masked = if mask.is_some() { 0x80 } else { 0 };
    let mut frame = vec![if last { 0x80 | kind } else { kind }];
    match payload.len() {
        length if length <= MAX_CONTROL => frame.push(masked | length as u8),
        length => match u16::try_from(length) {
            Ok(length) => {
                frame.push(masked | 126);
                frame.extend(length.to_be_bytes());
            }
            Err(_) => {
                frame.push(masked | 127);
                frame.extend((length as u64).to_be_bytes());
            }
        },
    }
    let Some(mask) = mask else {
        frame.extend(payload);
        return frame;
    };
    frame.extend(mask);
    frame.extend(unmasked(payload, mask));
    frame
}

/// `payload` with `mask` put on, or taken off.
fn unmasked(payload: &[u8], mask: [u8; 4]) -> impl Iterator<Item = u8> {
    payload
        .iter()
        .zip(mask.into_iter().cycle())
        .map(|(byte, mask)| byte ^ mask)
}

/// A frame as it came.
struct Frame {
    last: bool,
    kind: u8,
    payload: Vec<u8>,
}

/// Reads the messages of a WebSocket off a stream, one after another.
pub(crate) struct Frames {
    /// Which end reads them.
    end: End,
    /// Read, and not yet taken.
    buffer: Vec<u8>,
    /// What's come of a message in more than one frame.
    message: Option<Vec<u8>>,
}

impl Frames {
    /// Those `end` is sent, the first of them in `read` already.
    fn new(end: End, read: Vec<u8>) -> Self {
        Self {
            end,
            buffer: read,
            message: None,
        }
    }

    /// What comes next: `None` once the stream ends between frames. After a
    /// read that failed, it goes on where it was.
    pub(crate) fn next(&mut self, stream: &mut impl Read) -> io::Result<Option<Incoming>> {
        loop {
            if let Some(incoming) = self.take()? {
                return Ok(Some(incoming));
            }
            if !self.fill(stream)? {
                return match self.buffer.is_empty() {
                    true => Ok(None),
                    false => Err(io::ErrorKind::UnexpectedEof.into()),
                };
            }
        }
    }

    /// What's next of what was read: `None` where that isn't all there yet.
    fn take(&mut self) -> io::Result<Option<Incoming>> {
        while let Some(frame) = self.frame()? {
            let control = frame.kind & 0x8 != 0;
            if control && (!frame.last || frame.payload.len() > MAX_CONTROL) {
                return Err(invalid("a control frame too long"));
            }
            match frame.kind {
                CLOSE => return Ok(Some(Incoming::Close)),
                PING => return Ok(Some(Incoming::Ping(frame.payload))),
                PONG => {}
                TEXT | BINARY if self.message.is_some() => {
                    return Err(invalid("a message inside another"));
                }
                TEXT | BINARY if frame.last => return Ok(Some(Incoming::Message(frame.payload))),
                TEXT | BINARY => self.message = Some(frame.payload),
                CONTINUATION => {
                    let mut message =
                        (self.message.take()).ok_or_else(|| invalid("the rest of no message"))?;
                    if message.len() + frame.payload.len() > MAX_MESSAGE {
                        return Err(invalid("a message too long"));
                    }
                    message.extend(frame.payload);
                    if frame.last {
                        return Ok(Some(Incoming::Message(message)));
                    }
                    self.message = Some(message);
                }
                _ => return Err(invalid("a frame of no known kind")),
            }
        }
        Ok(None)
    }

    /// The next frame of what was read, once all of it is there.
    fn frame(&mut self) -> io::Result<Option<Frame>> {
        let Some((&[first, second], rest)) = self.buffer.split_first_chunk() else {
            return Ok(None);
        };
        if first & 0x70 != 0 {
            return Err(invalid("a frame extended"));
        }
        // Only a client's are masked.
        let masked = second & 0x80 != 0;
        if masked == (self.end == End::Client) {
            return Err(invalid("a frame masked as this end's are"));
        }
        let (length, rest) = match second & 0x7f {
            126 => match rest.split_first_chunk() {
                Some((length, rest)) => (u16::from_be_bytes(*length).into(), rest),
                None => return Ok(None),
            },
            127 => match rest.split_first_chunk() {
                Some((length, rest)) => (u64::from_be_bytes(*length), rest),
                None => return Ok(None),
            },
            length => (length.into(), rest),
        };
        let length = usize::try_from(length)
            .ok()
            .filter(|length| *length <= MAX_MESSAGE)
            .ok_or_else(|| invalid("a message too long"))?;
        let (mask, rest) = match rest.split_first_chunk() {
            _ if !masked => (None, rest),
            Some((mask, rest)) => (Some(*mask), rest),
            None => return Ok(None),
        };
        let Some(payload) = rest.get(..length) else {
            return Ok(None);
        };
        let frame = Frame {
            last: first & 0x80 != 0,
            kind: first & 0x0f,
            payload: match mask {
                Some(mask) => unmasked(payload, mask).collect(),
                None => payload.to_vec(),
            },
        };
        let left = rest.len() - length;
        self.buffer.drain(..self.buffer.len() - left);
        Ok(Some(frame))
    }

    /// Read more: false at the end of the stream.
    fn fill(&mut self, stream: &mut impl Read) -> io::Result<bool> {
        let mut chunk = [0; READ];
        let read = loop {
            match stream.read(&mut chunk) {
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                read => break read?,
            }
        };
        self.buffer.extend_from_slice(&chunk[..read]);
        Ok(read > 0)
    }
}

#[cfg(test)]
#[path = "tests/websocket_fuzz.rs"]
mod fuzz;
#[cfg(test)]
#[path = "tests/websocket_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/websocket.rs"]
mod tests;
