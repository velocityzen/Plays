//! Reads HTTP/1.1 and RTSP/1.0 messages from a connection.
//!
//! A message has a start line, headers and a body. The length of the body
//! comes from the `Content-Length` header, from chunks, or from the end of the
//! stream. The size of a message has a limit, and a [`Deadline`] limits the
//! time that a message can take.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use crate::clock::Clock;

/// The most of a head or a body taken: a description, an answer or an
/// event is a few kilobytes.
const MAX_HEAD: usize = 64 * 1024;
const MAX_BODY: usize = 1024 * 1024;
/// How much is read off a stream at a time.
const READ: usize = 8 * 1024;

/// The start line and the headers of a message.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Head {
    /// The start line, such as `GET / HTTP/1.1` or `HTTP/1.1 200 OK`.
    pub start: String,
    /// The names and values of the headers, in order.
    pub headers: Vec<(String, String)>,
}

impl Head {
    /// Parses the lines of a head. A line can end with CRLF or with LF.
    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let start = lines.next()?.trim().to_owned();
        if start.is_empty() {
            return None;
        }
        let headers = lines
            .take_while(|line| !line.trim().is_empty())
            .filter_map(|line| {
                let (name, value) = line.split_once(':')?;
                Some((name.trim().to_owned(), value.trim().to_owned()))
            })
            .collect();
        Some(Self { start, headers })
    }

    /// Returns the value of a header. The case of `name` does not matter.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// Returns the status code, if this is a response.
    pub fn status(&self) -> Option<u16> {
        let mut words = self.start.split_whitespace();
        words
            .next()
            .filter(|version| version.starts_with("HTTP/"))?;
        words.next()?.parse().ok()
    }

    /// Returns the method and the path, if this is a request.
    pub fn request(&self) -> Option<(&str, &str)> {
        let mut words = self.start.split_whitespace();
        let method = words.next()?;
        let path = words.next()?;
        words
            .next()
            .filter(|version| version.starts_with("HTTP/"))?;
        Some((method, path))
    }
}

/// A complete message.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Message {
    /// The start line and the headers.
    pub head: Head,
    /// The body. It is empty if the message has none.
    pub body: Vec<u8>,
}

impl Message {
    /// Returns the value of a header. The case of `name` does not matter.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.head.header(name)
    }

    /// Returns the body as text. Bytes that are not valid UTF-8 become
    /// replacement characters.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// Reads the only message of a stream, such as a response on a connection
    /// that closes after it.
    ///
    /// The `to_end` argument controls a body without a length. If it is
    /// `true`, as for a response, the body continues to the end of the stream.
    /// If it is `false`, as for a request, the body is empty.
    ///
    /// # Errors
    ///
    /// Returns an error if the stream fails or ends too early, or if the
    /// message is not valid or too large.
    pub fn read(stream: impl Read, to_end: bool) -> io::Result<Self> {
        Reader::default()
            .read(stream, to_end)?
            .ok_or_else(|| closed("before a message"))
    }
}

/// Reads several messages from one stream.
///
/// It can read part of the next message in advance, and keeps that part for
/// the next call.
#[derive(Default)]
pub struct Reader {
    buffer: Vec<u8>,
    /// Where what's yet to be taken from `buffer` starts.
    at: usize,
}

impl Reader {
    /// Reads the next message. Returns `None` if the stream ends between two
    /// messages.
    ///
    /// The `to_end` argument has the same meaning as for [`Message::read`].
    /// Pass `false` for a connection that stays open.
    ///
    /// # Errors
    ///
    /// Returns an error if the stream fails or ends inside a message, or if
    /// the message is not valid or too large.
    pub fn read(&mut self, mut stream: impl Read, to_end: bool) -> io::Result<Option<Message>> {
        let Some(head) = self.head(&mut stream)? else {
            return Ok(None);
        };
        let chunked = head
            .header("Transfer-Encoding")
            .is_some_and(|coding| coding.to_ascii_lowercase().contains("chunked"));
        let body = if chunked {
            self.chunks(&mut stream)?
        } else if let Some(length) = head.header("Content-Length") {
            let length: usize = length
                .parse()
                .map_err(|_| invalid("a Content-Length that isn't a number"))?;
            if length > MAX_BODY {
                return Err(invalid("a body too long"));
            }
            self.take(&mut stream, length)?
        } else if to_end {
            self.rest(&mut stream)?
        } else {
            Vec::new()
        };
        Ok(Some(Message { head, body }))
    }

    /// Returns the bytes that were read after the last message.
    ///
    /// Use this function when the connection changes to a different protocol,
    /// such as WebSocket.
    pub fn left(mut self) -> Vec<u8> {
        self.buffer.split_off(self.at)
    }

    /// The head, to the blank line after its headers; blank lines before
    /// its start line are skipped. `None` if the stream ends before it.
    fn head(&mut self, stream: &mut impl Read) -> io::Result<Option<Head>> {
        let mut head = Vec::new();
        // The blank lines skipped count too, so they can't go on forever.
        let mut taken = 0;
        loop {
            let Some(line) = self.line(stream, MAX_HEAD - taken)? else {
                return if head.is_empty() {
                    Ok(None)
                } else {
                    Err(closed("in the head"))
                };
            };
            taken += line.len();
            let blank = is_blank(&line);
            if blank && head.is_empty() {
                continue;
            }
            head.extend_from_slice(&line);
            if blank {
                break;
            }
        }
        Head::parse(&String::from_utf8_lossy(&head))
            .map(Some)
            .ok_or_else(|| invalid("no start line"))
    }

    /// A chunked body, and the trailer after its last chunk.
    fn chunks(&mut self, stream: &mut impl Read) -> io::Result<Vec<u8>> {
        let mut body = Vec::new();
        loop {
            let line = self
                .line(stream, MAX_HEAD)?
                .ok_or_else(|| closed("in the body"))?;
            let line = String::from_utf8_lossy(&line);
            let size = line.trim().split(';').next().unwrap_or_default();
            let size =
                usize::from_str_radix(size.trim(), 16).map_err(|_| invalid("a bad chunk size"))?;
            if size == 0 {
                // The trailer, to its blank line or the end of the stream.
                let mut taken = 0;
                while let Some(line) = self.line(stream, MAX_HEAD - taken)? {
                    taken += line.len();
                    if is_blank(&line) {
                        break;
                    }
                }
                return Ok(body);
            }
            // Not `body.len() + size`, which a chunk size could overflow.
            if size > MAX_BODY - body.len() {
                return Err(invalid("a body too long"));
            }
            body.extend(self.take(stream, size)?);
            // The line break after the chunk.
            self.line(stream, MAX_HEAD)?;
        }
    }

    /// The next line, with its line break; `None` if the stream ends
    /// before any of it. One longer than `limit` is an error.
    fn line(&mut self, stream: &mut impl Read, limit: usize) -> io::Result<Option<Vec<u8>>> {
        // How much of what's pending has no line break, so isn't searched
        // again.
        let mut searched = 0;
        loop {
            let pending = &self.buffer[self.at..];
            if let Some(end) = pending[searched..].iter().position(|&byte| byte == b'\n') {
                let end = searched + end + 1;
                if end > limit {
                    return Err(invalid("a line too long"));
                }
                let line = pending[..end].to_vec();
                self.at += end;
                return Ok(Some(line));
            }
            searched = pending.len();
            if searched > limit {
                return Err(invalid("a line too long"));
            }
            if !self.fill(stream)? {
                return if self.buffer.len() == self.at {
                    Ok(None)
                } else {
                    Err(closed("in a line"))
                };
            }
        }
    }

    /// The next `n` bytes; the stream ending first is an error.
    fn take(&mut self, stream: &mut impl Read, n: usize) -> io::Result<Vec<u8>> {
        while self.buffer.len() - self.at < n {
            if !self.fill(stream)? {
                return Err(closed("in the body"));
            }
        }
        let taken = self.buffer[self.at..self.at + n].to_vec();
        self.at += n;
        Ok(taken)
    }

    /// The rest of the stream, which may be no longer than a body.
    fn rest(&mut self, stream: &mut impl Read) -> io::Result<Vec<u8>> {
        loop {
            if self.buffer.len() - self.at > MAX_BODY {
                return Err(invalid("a body too long"));
            }
            if !self.fill(stream)? {
                break;
            }
        }
        let rest = self.buffer.split_off(self.at);
        self.buffer.clear();
        self.at = 0;
        Ok(rest)
    }

    /// Read more after what's pending, letting go of what's taken; false
    /// at the end of the stream.
    fn fill(&mut self, stream: &mut impl Read) -> io::Result<bool> {
        self.buffer.drain(..self.at);
        self.at = 0;
        let mut chunk = [0; READ];
        let n = loop {
            match stream.read(&mut chunk) {
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                read => break read?,
            }
        };
        self.buffer.extend_from_slice(&chunk[..n]);
        Ok(n > 0)
    }
}

fn is_blank(line: &[u8]) -> bool {
    line.iter().all(u8::is_ascii_whitespace)
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

fn closed(within: &str) -> io::Error {
    io::Error::new(io::ErrorKind::UnexpectedEof, format!("closed {within}"))
}

/// A stream with a time limit for reads.
pub trait ReadTimeout {
    /// Sets the longest time that a read can wait. `None` removes the limit.
    ///
    /// # Errors
    ///
    /// Returns an error if the stream does not accept the limit.
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
}

impl ReadTimeout for TcpStream {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_read_timeout(self, timeout)
    }
}

impl<T: ReadTimeout + ?Sized> ReadTimeout for &T {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        (**self).set_read_timeout(timeout)
    }
}

impl<T: ReadTimeout + ?Sized> ReadTimeout for &mut T {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        (**self).set_read_timeout(timeout)
    }
}

/// A stream with a time limit for writes.
pub trait WriteTimeout {
    /// Sets the longest time that a write can wait. `None` removes the limit.
    ///
    /// # Errors
    ///
    /// Returns an error if the stream does not accept the limit.
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
}

impl WriteTimeout for TcpStream {
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        TcpStream::set_write_timeout(self, timeout)
    }
}

impl<T: WriteTimeout + ?Sized> WriteTimeout for &T {
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        (**self).set_write_timeout(timeout)
    }
}

/// A stream with a time limit for a whole message.
///
/// A normal time limit applies to each read or write. A device that sends one
/// byte at a time never reaches such a limit. With this type, all reads and
/// writes together must finish before the deadline.
pub struct Deadline<S> {
    stream: S,
    /// What's left is read off, the system's but in a test.
    clock: Clock,
    /// None while there's none: reads and writes then wait as long as the
    /// stream's own timeouts say.
    until: Option<Instant>,
}

impl<S> Deadline<S> {
    /// Wraps `stream` with a deadline that is the time `within` from now.
    pub fn new(stream: S, within: Duration) -> Self {
        let mut deadline = Self::unset(stream);
        deadline.start(within);
        deadline
    }

    /// Wraps `stream` without a deadline. Call [`start`](Self::start) to set
    /// one.
    pub fn unset(stream: S) -> Self {
        Self::with_clock(stream, Clock::system())
    }

    /// Wraps `stream` without a deadline, and measures later deadlines with
    /// `clock`.
    pub fn with_clock(stream: S, clock: Clock) -> Self {
        Self {
            stream,
            clock,
            until: None,
        }
    }

    /// Sets the deadline to the time `within` from now, for example before
    /// each message.
    pub fn start(&mut self, within: Duration) {
        self.start_from(self.clock.now(), within);
    }

    /// Sets the deadline to the time `within` after `from`.
    ///
    /// Use this function when the time started before the stream was wrapped,
    /// for example when the connection was accepted.
    pub fn start_from(&mut self, from: Instant, within: Duration) {
        self.until = from.checked_add(within);
        #[cfg(any(test, feature = "testing"))]
        self.clock.note_deadline();
    }

    /// Returns the wrapped stream.
    pub fn get_ref(&self) -> &S {
        &self.stream
    }
}

impl<S> Deadline<S> {
    /// How long is left till the deadline, if there is one: an error once
    /// it's past.
    fn left(&self) -> io::Result<Option<Duration>> {
        let Some(until) = self.until else {
            return Ok(None);
        };
        let left = until.saturating_duration_since(self.clock.now());
        if left.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "no whole message in time",
            ));
        }
        Ok(Some(left))
    }
}

impl<S: Read + ReadTimeout> Read for Deadline<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if let Some(left) = self.left()? {
            self.stream.set_read_timeout(Some(left))?;
        }
        self.stream.read(buf)
    }
}

impl<S: Write + WriteTimeout> Write for Deadline<S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Some(left) = self.left()? {
            self.stream.set_write_timeout(Some(left))?;
        }
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

#[cfg(test)]
#[path = "tests/http_fuzz.rs"]
mod fuzz;
#[cfg(test)]
#[path = "tests/http_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/http.rs"]
mod tests;
