//! A small HTTP/1.1 server: a thread for each connection, kept open between
//! requests, with GET, HEAD and OPTIONS; byte ranges of whatever has a
//! known length; and the CORS headers Chromecast's receiver needs.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{IpAddr, Shutdown, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(test))]
use std::sync::{Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use mio::{Events, Interest, Poll, Token, Waker};
use network::Accepted;
use network::clock::Clock;
use network::http::{Deadline, Head};
#[cfg(not(test))]
use network::lock;
use network::sync::Stop;
#[cfg(test)]
use network::sync::{Changing, Watched};

use crate::job::Chunks;

/// How long a kept-open connection waits for its next request, head and
/// all: one sent a byte at a time takes no longer.
pub(crate) const IDLE: Duration = Duration::from_secs(30);
/// How many connections are served at once; more are closed as they come.
pub(crate) const MAX_CONNECTIONS: usize = 64;
/// How many of them one device may have: as many as a player opens at
/// once, for the playlist, a segment or two ahead, and subtitles, but not
/// so many that one, another app on a TV or a player gone wrong, keeps
/// out the devices of other casts.
pub(crate) const MAX_PER_PEER: usize = 8;
/// How long to wait after taking a connection failed, as it does while
/// the app is out of file descriptors, before trying again.
const ACCEPT_AGAIN: Duration = Duration::from_millis(100);
/// What wakes a listener's thread: a connection to take, or its waker.
const CONNECTION: Token = Token(0);
const WOKEN: Token = Token(1);
/// How long a write may stall, as a paused TV's does, before giving up.
const STALL: Duration = Duration::from_secs(300);
/// The most a request's line and headers may take.
const MAX_HEAD: usize = 16 * 1024;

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
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// A query parameter's value.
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
}

impl Body {
    fn len(&self) -> Option<u64> {
        match self {
            Self::Empty => Some(0),
            Self::Bytes(bytes) => Some(bytes.len() as u64),
            Self::File { len, .. } => Some(*len),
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
    pub fn new(status: u16, body: Body) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body,
        }
    }

    pub fn bytes(content_type: &str, bytes: impl Into<Arc<Vec<u8>>>) -> Self {
        Self::new(200, Body::Bytes(bytes.into())).with("Content-Type", content_type)
    }

    pub fn text(content_type: &str, text: String) -> Self {
        Self::bytes(content_type, Arc::new(text.into_bytes()))
    }

    /// What a HEAD of something not made yet is answered with: what a
    /// GET is, but of no length known, as making it is what a GET does.
    pub fn unmade(content_type: &str) -> Self {
        Self::new(200, Body::Stream(Chunks::none())).with("Content-Type", content_type)
    }

    pub fn status(status: u16) -> Self {
        Self::new(status, Body::Empty)
    }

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

/// A listener whose thread sleeps till there's a connection to take, or
/// it's woken to see it's told to stop: no timer wakes it. Woken by a
/// `Waker`, not a connection of its own, as this computer may not reach
/// the address it listens at, where it isn't let on the local network or
/// has left it.
pub(crate) struct Listener {
    listener: mio::net::TcpListener,
    poll: Poll,
    events: Events,
}

impl Listener {
    /// Listening with `listener`, and what wakes it.
    pub(crate) fn new(listener: TcpListener) -> io::Result<(Self, Waker)> {
        listener.set_nonblocking(true)?;
        let mut listener = mio::net::TcpListener::from_std(listener);
        let poll = Poll::new()?;
        (poll.registry()).register(&mut listener, CONNECTION, Interest::READABLE)?;
        let waker = Waker::new(poll.registry(), WOKEN)?;
        let events = Events::with_capacity(2);
        Ok((
            Self {
                listener,
                poll,
                events,
            },
            waker,
        ))
    }

    /// Sleep till there may be a connection to take, it's woken, or
    /// `most` passes.
    fn wait(&mut self, most: Option<Duration>) -> io::Result<()> {
        match self.poll.poll(&mut self.events, most) {
            Err(err) if err.kind() != io::ErrorKind::Interrupted => Err(err),
            _ => Ok(()),
        }
    }
}

/// Accept connections from the peers `admit` lets in until told to
/// `stop`, each kept in `connections` while it's open, its requests timed
/// by `clock`. Others are closed as they come, before they take one of
/// the places or a thread. Each is `Accepted` as it's taken, so it closes
/// for the device however it's let go of.
pub(crate) fn serve(
    mut listener: Listener,
    handler: Handler,
    admit: impl Fn(IpAddr) -> bool,
    connections: Arc<Connections>,
    stop: &Stop,
    clock: &Clock,
) {
    while !stop.stopped() {
        let stream = match listener.listener.accept() {
            Ok((stream, _)) => Accepted::from(TcpStream::from(stream)),
            // Taken them all: till there's another, or it's woken.
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                if let Err(err) = listener.wait(None) {
                    log::warn!("stream server: can't wait for a connection: {err}");
                    if stop.wait(ACCEPT_AGAIN) {
                        return;
                    }
                }
                continue;
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            // Still there to take, or another may come: trying again
            // after a while, unless it's woken.
            Err(err) => {
                log::debug!("can't take a connection: {err}");
                if let Err(err) = listener.wait(Some(ACCEPT_AGAIN)) {
                    log::warn!("stream server: can't wait for a connection: {err}");
                    if stop.wait(ACCEPT_AGAIN) {
                        return;
                    }
                }
                continue;
            }
        };
        // Taken as the listener is, on macOS.
        if let Err(err) = stream.set_nonblocking(false) {
            log::debug!("can't take a connection: {err}");
            continue;
        }
        // As an address of its own version, where IPv4's comes to IPv6's
        // listener.
        let peer = match stream.peer_addr().map(|peer| peer.ip().to_canonical()) {
            Ok(peer) if admit(peer) => peer,
            Ok(peer) => {
                log::debug!("{peer} isn't let in; closing");
                continue;
            }
            Err(err) => {
                log::debug!("can't take a connection: {err}");
                continue;
            }
        };
        // Its first request is timed from when it's taken.
        let taken = clock.now();
        let Some(slot) = connections.take(&stream, peer) else {
            continue;
        };
        let handler = Arc::clone(&handler);
        let clock = clock.clone();
        let spawned = thread::Builder::new()
            .name("stream-server connection".into())
            .spawn(move || {
                let _slot = slot;
                if let Err(err) = connection(stream, (taken, clock), &handler) {
                    log::debug!("a connection ended: {err}");
                }
            });
        if let Err(err) = spawned {
            log::warn!("can't take a connection: {err}");
        }
    }
}

/// The connections open, each with the peer it's from, to close those
/// no longer served.
#[derive(Default)]
pub(crate) struct Connections {
    #[cfg(not(test))]
    open: Mutex<Open>,
    /// In tests, watched, so a test waits for as many as it looks for.
    #[cfg(test)]
    open: Watched<Open>,
    taken: AtomicU64,
}

/// Each connection open, by its number, with the peer it's from.
type Open = HashMap<u64, (IpAddr, TcpStream)>;

impl Connections {
    #[cfg(not(test))]
    fn open(&self) -> MutexGuard<'_, Open> {
        lock(&self.open)
    }

    /// The connections open, those waiting on them told once let go of.
    #[cfg(test)]
    fn open(&self) -> Changing<'_, Open> {
        self.open.lock()
    }

    /// A place for `stream`, from `peer`, unless `MAX_CONNECTIONS` are
    /// open, or `MAX_PER_PEER` from `peer`.
    fn take(self: &Arc<Self>, stream: &TcpStream, peer: IpAddr) -> Option<Slot> {
        let kept = stream
            .try_clone()
            .inspect_err(|err| log::debug!("can't take a connection: {err}"))
            .ok()?;
        let mut open = self.open();
        if open.len() >= MAX_CONNECTIONS {
            log::debug!("{MAX_CONNECTIONS} connections open; closing {peer}'s");
            return None;
        }
        if open.values().filter(|(from, _)| *from == peer).count() >= MAX_PER_PEER {
            log::debug!("{MAX_PER_PEER} connections open from {peer}; closing another");
            return None;
        }
        let id = self.taken.fetch_add(1, Ordering::Relaxed);
        open.insert(id, (peer, kept));
        Some(Slot {
            connections: Arc::clone(self),
            id,
        })
    }

    /// Close those from the peers `keep` doesn't keep, whatever they're
    /// doing: waiting for a request, or sending one's answer.
    pub(crate) fn close_unless(&self, keep: impl Fn(IpAddr) -> bool) {
        for (peer, stream) in self.open().values() {
            if !keep(*peer) {
                let _ = stream.shutdown(Shutdown::Both);
            }
        }
    }

    /// How many are open.
    pub(crate) fn len(&self) -> usize {
        self.open().len()
    }

    /// Once `count` are open, however long that takes.
    #[cfg(test)]
    pub(crate) fn wait_for(&self, count: usize) {
        self.open.wait_until(|open| open.len() == count);
    }
}

/// One of the `MAX_CONNECTIONS` served at once, given back when dropped.
struct Slot {
    connections: Arc<Connections>,
    id: u64,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.connections.open().remove(&self.id);
    }
}

/// Serve the requests on `stream`, timed by the clock: each read whole
/// within `IDLE` of the last answer, the first of when it was `taken`.
fn connection(
    stream: Accepted,
    (taken, clock): (Instant, Clock),
    handler: &Handler,
) -> io::Result<()> {
    stream.set_write_timeout(Some(STALL))?;
    let _ = stream.set_nodelay(true);
    let mut reader = Deadline::timed_by(stream.try_clone()?, clock);
    reader.start_from(taken, IDLE);
    let mut reader = BufReader::new(reader);
    let peer = stream.peer_addr()?.ip().to_canonical();
    let mut writer = stream;
    loop {
        let Some((mut request, keep_alive)) = read_request(&mut reader)? else {
            return Ok(());
        };
        request.peer = Some(peer);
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
        let keep_alive = write_response(&mut writer, &request, response, keep_alive)?;
        if !keep_alive {
            return Ok(());
        }
        reader.get_mut().start(IDLE);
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
    writer: &mut TcpStream,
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
            let copied = io::copy(&mut file.take(count), writer)?;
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
