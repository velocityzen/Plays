//! The part of the WebSocket protocol (RFC 6455) that the connection to a
//! server needs.
//!
//! It contains the handshake that changes an HTTP connection into a WebSocket,
//! and the frames that carry messages. The size of a received message has a
//! limit.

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

    /// What comes next: `None` once the stream ends between frames.
    pub(crate) fn next(&mut self, stream: &mut impl Read) -> io::Result<Option<Incoming>> {
        loop {
            let Some(frame) = self.frame(stream)? else {
                return Ok(None);
            };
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
    }

    /// The next frame: `None` once the stream ends before any of it.
    fn frame(&mut self, stream: &mut impl Read) -> io::Result<Option<Frame>> {
        if self.buffer.is_empty() && !self.fill(stream)? {
            return Ok(None);
        }
        let [first, second] = self.take(stream)?;
        if first & 0x70 != 0 {
            return Err(invalid("a frame extended"));
        }
        // Only a client's are masked.
        let masked = second & 0x80 != 0;
        if masked == (self.end == End::Client) {
            return Err(invalid("a frame masked as this end's are"));
        }
        let length = match second & 0x7f {
            126 => u16::from_be_bytes(self.take(stream)?).into(),
            127 => u64::from_be_bytes(self.take(stream)?),
            length => length.into(),
        };
        let length = usize::try_from(length)
            .ok()
            .filter(|length| *length <= MAX_MESSAGE)
            .ok_or_else(|| invalid("a message too long"))?;
        let mask = match masked {
            true => Some(self.take(stream)?),
            false => None,
        };
        self.wait_for(stream, length)?;
        let mut payload: Vec<u8> = self.buffer.drain(..length).collect();
        if let Some(mask) = mask {
            payload = unmasked(&payload, mask).collect();
        }
        Ok(Some(Frame {
            last: first & 0x80 != 0,
            kind: first & 0x0f,
            payload,
        }))
    }

    /// The next `N` bytes.
    fn take<const N: usize>(&mut self, stream: &mut impl Read) -> io::Result<[u8; N]> {
        self.wait_for(stream, N)?;
        let mut taken = [0; N];
        for (to, byte) in taken.iter_mut().zip(self.buffer.drain(..N)) {
            *to = byte;
        }
        Ok(taken)
    }

    /// Read till `length` bytes are there: the stream ending first is an
    /// error.
    fn wait_for(&mut self, stream: &mut impl Read, length: usize) -> io::Result<()> {
        while self.buffer.len() < length {
            if !self.fill(stream)? {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
        }
        Ok(())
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
