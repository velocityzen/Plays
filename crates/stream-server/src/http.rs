//! A small HTTP/1.1 server.
//!
//! Each connection has its own thread and stays open between requests. The
//! server supports GET, HEAD and OPTIONS, and byte ranges for content of a
//! known length. It sends the CORS headers that a Chromecast needs. If there
//! is a certificate, a client can also use TLS on the same port.

use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use network::clock::Clock;
use network::http::{Deadline, Head};
use network::listening::{Limits, Taken};
use rustls::{ServerConnection, StreamOwned};

use crate::certificate::Certificate;
use crate::job::Chunks;

/// How long a kept-open connection waits for its next request, head and
/// all: one sent a byte at a time takes no longer.
pub(crate) const IDLE: Duration = Duration::from_secs(30);
/// How many connections are served at once, and how many of them from one
/// device: as many as a player opens at once, for the playlist, a segment
/// or two ahead, and subtitles.
pub(crate) const LIMITS: Limits = Limits {
    all: 64,
    from_one: 8,
};
/// How long a write may stall, as a paused TV's does, before giving up.
const STALL: Duration = Duration::from_secs(300);
/// The most a request's line and headers may take.
const MAX_HEAD: usize = 16 * 1024;
/// What a TLS connection starts with, its handshake, and no request does.
const HANDSHAKE: u8 = 0x16;

pub(crate) const SERVER: &str = "stream-server/0.1 UPnP/1.0 DLNADOC/1.50";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Method {
    Get,
    Head,
    Options,
    Other,
}

#[derive(Debug)]
pub(crate) struct Request {
    pub method: Method,
    pub path: String,
    pub query: String,
    pub headers: Vec<(String, String)>,
    /// Who asked, when it came over the network.
    pub peer: Option<IpAddr>,
    /// Whether it came over TLS.
    pub secure: bool,
}

impl Request {
    /// Returns the value of a header.
    ///
    /// Upper and lower case are the same in `name`.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// Returns the value of a query parameter, without percent decoding.
    pub fn param(&self, name: &str) -> Option<&str> {
        self.query
            .split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value)
    }
}

pub(crate) enum Body {
    Empty,
    Bytes(Arc<Vec<u8>>),
    File {
        path: PathBuf,
        len: u64,
    },
    /// Of no known length, sent until the stream ends; the connection
    /// closes after it.
    Stream(Chunks),
    /// Of a known length, but made, or fetched, as it's sent, from where
    /// it's asked for.
    Made {
        len: u64,
        make: Make,
    },
}

/// Makes so many bytes from one on, of what's made as it's sent, in chunks.
pub(crate) type Make = Box<dyn FnOnce(u64, u64) -> Box<dyn Iterator<Item = Vec<u8>>> + Send>;

impl Body {
    fn len(&self) -> Option<u64> {
        match self {
            Self::Empty => Some(0),
            Self::Bytes(bytes) => Some(bytes.len() as u64),
            Self::File { len, .. } | Self::Made { len, .. } => Some(*len),
            Self::Stream(_) => None,
        }
    }
}

pub(crate) struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Body,
}

impl Response {
    /// Creates a response without headers.
    pub fn new(status: u16, body: Body) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body,
        }
    }

    /// Creates a response with status 200 from bytes.
    pub fn bytes(content_type: &str, bytes: impl Into<Arc<Vec<u8>>>) -> Self {
        Self::new(200, Body::Bytes(bytes.into())).with("Content-Type", content_type)
    }

    /// Creates a response with status 200 from text.
    pub fn text(content_type: &str, text: String) -> Self {
        Self::bytes(content_type, Arc::new(text.into_bytes()))
    }

    /// Creates the response to a HEAD request for content that does not exist
    /// yet.
    ///
    /// The response is like that of a GET request, but it has no length. Only
    /// a GET request makes the content.
    pub fn unmade(content_type: &str) -> Self {
        Self::new(200, Body::Stream(Chunks::none())).with("Content-Type", content_type)
    }

    /// Creates a response with a status and an empty body.
    pub fn status(status: u16) -> Self {
        Self::new(status, Body::Empty)
    }

    /// Adds a header, and returns the response.
    pub fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.to_owned(), value.into()));
        self
    }

    fn has(&self, name: &str) -> bool {
        self.headers
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case(name))
    }
}

pub(crate) type Handler = Arc<dyn Fn(&Request) -> Response + Send + Sync>;

/// A connection, plain or over TLS: requests are read from it, and answers
/// written to its `writer`.
trait Line: BufRead {
    /// Whether it's over TLS.
    const SECURE: bool;

    fn writer(&mut self) -> impl Write;

    /// The next request is to be read whole within `IDLE` from now.
    fn wait(&mut self);
}

/// A connection as it comes, its reads timed.
struct Plain<'a> {
    reader: BufReader<Deadline<&'a TcpStream>>,
    stream: &'a TcpStream,
}

impl Read for Plain<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.reader.read(buf)
    }
}

impl BufRead for Plain<'_> {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        self.reader.fill_buf()
    }

    fn consume(&mut self, amount: usize) {
        self.reader.consume(amount);
    }
}

impl Write for Plain<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

impl Line for Plain<'_> {
    const SECURE: bool = false;

    /// The socket itself, which the system copies a file to by itself on
    /// Linux.
    fn writer(&mut self) -> impl Write {
        self.stream
    }

    fn wait(&mut self) {
        self.reader.get_mut().start(IDLE);
    }
}

impl Line for StreamOwned<ServerConnection, Plain<'_>> {
    const SECURE: bool = true;

    fn writer(&mut self) -> impl Write {
        self
    }

    fn wait(&mut self) {
        self.sock.wait();
    }
}

/// Whether what `reader` reads first starts TLS; not where nothing comes.
fn starts_tls(reader: &mut impl BufRead) -> bool {
    loop {
        match reader.fill_buf() {
            Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
            read => return read.is_ok_and(|bytes| bytes.first() == Some(&HANDSHAKE)),
        }
    }
}

/// Answer the requests of a connection `taken` as `handler` does, timed
/// by `clock`, till it ends: over TLS where it starts that, shown the
/// `certificate`, if there's one.
pub(crate) fn serve(
    taken: &Taken,
    clock: &Clock,
    handler: &Handler,
    certificate: Option<&Certificate>,
) {
    if let Err(err) = connection(taken, clock, handler, certificate) {
        log::debug!("a connection ended: {err}");
    }
}

/// Serve the requests on a connection, timed by the clock: each read whole
/// within `IDLE` of the last answer, the first of when it was taken, TLS's
/// handshake with it.
fn connection(
    taken: &Taken,
    clock: &Clock,
    handler: &Handler,
    certificate: Option<&Certificate>,
) -> io::Result<()> {
    let stream: &TcpStream = &taken.stream;
    stream.set_write_timeout(Some(STALL))?;
    let _ = stream.set_nodelay(true);
    let mut reader = Deadline::with_clock(stream, clock.clone());
    reader.start_from(taken.at, IDLE);
    let mut plain = Plain {
        reader: BufReader::new(reader),
        stream,
    };
    if !starts_tls(&mut plain) {
        return answer(&mut plain, taken.from, handler);
    }
    let certificate = certificate.ok_or_else(|| io::Error::other("no certificate for TLS"))?;
    let tls = ServerConnection::new(certificate.config()).map_err(io::Error::other)?;
    let mut secure = StreamOwned::new(tls, plain);
    answer(&mut secure, taken.from, handler)?;
    // Said over, so the other end knows nothing was cut off. Not in the
    // handshake, whose end it would wait for.
    if !secure.conn.is_handshaking() {
        secure.conn.send_close_notify();
        secure.flush()?;
    }
    Ok(())
}

/// Answer the requests from `peer` on `line`, one after another.
fn answer<L: Line>(line: &mut L, peer: IpAddr, handler: &Handler) -> io::Result<()> {
    loop {
        let Some((mut request, keep_alive)) = read_request(line)? else {
            return Ok(());
        };
        request.peer = Some(peer);
        request.secure = L::SECURE;
        let response = if request.method == Method::Options {
            Response::status(204)
                .with("Access-Control-Allow-Methods", "GET, HEAD, OPTIONS")
                .with(
                    "Access-Control-Allow-Headers",
                    request
                        .header("access-control-request-headers")
                        .unwrap_or("Range, Content-Type"),
                )
                .with("Access-Control-Max-Age", "86400")
        } else if request.method == Method::Other {
            Response::status(405).with("Allow", "GET, HEAD, OPTIONS")
        } else {
            handler(&request)
        };
        let keep_alive = write_response(line.writer(), &request, response, keep_alive)?;
        if !keep_alive {
            return Ok(());
        }
        line.wait();
    }
}

/// The next line of a request's head into `line`, reading no further than
/// what `size` leaves of `MAX_HEAD`; how long it was, 0 at the end.
fn read_head_line(
    reader: &mut impl BufRead,
    line: &mut String,
    size: &mut usize,
) -> io::Result<usize> {
    let left = MAX_HEAD - *size;
    let mut bytes = Vec::new();
    // A byte past what's left, to tell a line that fits from one that doesn't.
    let n = reader
        .by_ref()
        .take(left as u64 + 1)
        .read_until(b'\n', &mut bytes)?;
    if n > left {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "a request's head too long",
        ));
    }
    *size += n;
    *line = String::from_utf8(bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "a head that isn't text"))?;
    Ok(n)
}

/// The next request, and whether the connection may stay open after it;
/// `None` when the client closed the connection.
fn read_request(reader: &mut impl BufRead) -> io::Result<Option<(Request, bool)>> {
    let mut line = String::new();
    // What of `MAX_HEAD` is used, blank lines before the request too.
    let mut size = 0;
    let mut text = String::new();
    // Blank lines between requests are allowed.
    loop {
        match read_head_line(reader, &mut line, &mut size) {
            Ok(0) => return Ok(None),
            Ok(_) if line.trim().is_empty() => continue,
            Ok(_) => {
                text.push_str(&line);
                break;
            }
            Err(err)
                if matches!(
                    err.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                return Ok(None);
            }
            Err(err) => return Err(err),
        }
    }
    // The headers, to the blank line after them.
    while read_head_line(reader, &mut line, &mut size)? > 0 && !line.trim().is_empty() {
        text.push_str(&line);
    }
    let malformed = || io::Error::new(io::ErrorKind::InvalidData, "a malformed request");
    let head = Head::parse(&text).ok_or_else(malformed)?;
    let (method, target) = head.request().ok_or_else(malformed)?;
    let method = match method {
        "GET" => Method::Get,
        "HEAD" => Method::Head,
        "OPTIONS" => Method::Options,
        _ => Method::Other,
    };
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let (path, query) = (path.to_owned(), query.to_owned());
    let Head { start, headers } = head;
    let request = Request {
        method,
        path,
        query,
        headers,
        peer: None,
        secure: false,
    };
    // Whatever body came with it isn't wanted, but is read past.
    if let Some(len) = request
        .header("content-length")
        .and_then(|len| len.parse::<u64>().ok())
    {
        io::copy(&mut reader.by_ref().take(len), &mut io::sink())?;
    }
    let connection = request.header("connection").map(str::to_ascii_lowercase);
    let keep_alive = match start.split_whitespace().nth(2) {
        Some("HTTP/1.0") => connection.as_deref() == Some("keep-alive"),
        _ => connection.as_deref() != Some("close"),
    };
    Ok(Some((request, keep_alive)))
}

/// A byte range a request asks for, of something `len` long: `Ok(None)`
/// for all of it, as for none asked for, or several at once, or one that
/// isn't a byte range, ill-formed or ending before it starts, which RFC
/// 9110 (§14.2) has ignored; `Err` for one that can't be had, all of it
/// past the end.
pub(crate) fn range(header: Option<&str>, len: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(spec) = header.and_then(|header| header.trim().strip_prefix("bytes=")) else {
        return Ok(None);
    };
    // Several ranges at once are answered with all of it, as HTTP allows.
    if spec.contains(',') {
        return Ok(None);
    }
    let Some((first, last)) = spec.split_once('-') else {
        return Ok(None);
    };
    let (first, last) = (first.trim(), last.trim());
    if first.is_empty() {
        // The last `suffix` bytes.
        return match number(last) {
            None => Ok(None),
            Some(0) => Err(()),
            Some(suffix) => {
                let end = len.checked_sub(1).ok_or(())?;
                Ok(Some((len.saturating_sub(suffix), end)))
            }
        };
    }
    let Some(start) = number(first) else {
        return Ok(None);
    };
    let end = match (last.is_empty(), number(last)) {
        (true, _) => u64::MAX,
        (false, Some(end)) if end >= start => end,
        (false, _) => return Ok(None),
    };
    if start >= len {
        return Err(());
    }
    Ok(Some((start, end.min(len - 1))))
}

/// The number `digits` say, one too big for a `u64` the most there is;
/// `None` if they aren't digits.
fn number(digits: &str) -> Option<u64> {
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some(digits.parse().unwrap_or(u64::MAX))
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        206 => "Partial Content",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        416 => "Range Not Satisfiable",
        500 => "Internal Server Error",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    }
}

/// Send the response, taking the range the request asks for; returns
/// whether the connection stays open.
fn write_response(
    mut writer: impl Write,
    request: &Request,
    mut response: Response,
    keep_alive: bool,
) -> io::Result<bool> {
    let len = response.body.len();
    let mut slice = None;
    if response.status == 200
        && let Some(len) = len
    {
        match range(request.header("range"), len) {
            Ok(Some((start, end))) => {
                response.status = 206;
                response
                    .headers
                    .push(("Content-Range".into(), format!("bytes {start}-{end}/{len}")));
                slice = Some((start, end - start + 1));
            }
            Ok(None) => {}
            Err(()) => {
                response = Response::status(416).with("Content-Range", format!("bytes */{len}"));
            }
        }
    }
    let streaming = matches!(response.body, Body::Stream(_));
    let keep_alive = keep_alive && !streaming;
    let len = response.body.len();
    let sent = slice.map_or(len, |(_, count)| Some(count));

    let mut head = format!(
        "HTTP/1.1 {} {}\r\n",
        response.status,
        reason(response.status)
    );
    let mut header = |name: &str, value: &str| {
        head.push_str(name);
        head.push_str(": ");
        head.push_str(value);
        head.push_str("\r\n");
    };
    header("Server", SERVER);
    header("Access-Control-Allow-Origin", "*");
    header(
        "Access-Control-Expose-Headers",
        "Content-Length, Content-Range, Accept-Ranges",
    );
    // A 204 says nothing of a length (RFC 9110, §8.6).
    if let Some(sent) = sent.filter(|_| response.status != 204) {
        header("Content-Length", &sent.to_string());
        if response.status == 200 || response.status == 206 {
            header("Accept-Ranges", "bytes");
        }
    }
    header(
        "Connection",
        if keep_alive { "keep-alive" } else { "close" },
    );
    for (name, value) in &response.headers {
        header(name, value);
    }
    if !response.has("Content-Type") && len.is_some_and(|len| len > 0) {
        header("Content-Type", "application/octet-stream");
    }
    head.push_str("\r\n");
    writer.write_all(head.as_bytes())?;
    if request.method == Method::Head {
        writer.flush()?;
        return Ok(keep_alive);
    }

    let (offset, count) = slice.unwrap_or((0, len.unwrap_or(0)));
    match response.body {
        Body::Empty => {}
        Body::Bytes(bytes) => {
            writer.write_all(&bytes[offset as usize..(offset + count) as usize])?;
        }
        Body::File { path, .. } => {
            let mut file = File::open(path)?;
            file.seek(SeekFrom::Start(offset))?;
            let copied = io::copy(&mut file.take(count), &mut writer)?;
            if copied < count {
                // The file got shorter; the length sent was a lie.
                return Ok(false);
            }
        }
        Body::Stream(chunks) => {
            for chunk in chunks {
                writer.write_all(&chunk)?;
            }
        }
        Body::Made { make, .. } => {
            let mut left = count;
            for chunk in make(offset, count) {
                writer.write_all(&chunk)?;
                left = left.saturating_sub(chunk.len() as u64);
            }
            if left > 0 {
                // It couldn't be made; the length sent was a lie.
                return Ok(false);
            }
        }
    }
    writer.flush()?;
    Ok(keep_alive)
}

#[cfg(test)]
#[path = "tests/http_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/http.rs"]
mod tests;
