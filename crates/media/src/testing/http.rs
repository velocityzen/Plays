//! Small HTTP servers on this computer, for tests of network streams.
//!
//! Each server uses a free port of `127.0.0.1`, and runs until the test
//! program ends.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::clock::Time;
use crate::testing::Gate;

/// The paths that clients requested, in order.
pub type Asked = Arc<Mutex<Vec<String>>>;

/// What a test makes to serve at a path, in place of the file there:
/// `None` for the file.
type Made = Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

/// How each response pauses halfway through, like a congested
/// connection's, its ranges not offered: till its client goes, or till
/// the test opens a gate.
#[derive(Clone)]
enum Stall {
    TillGone,
    Till(Arc<Gate>),
}

/// Serves the files in `dir`, and returns the address of the server. It
/// accepts byte ranges, as a normal web server does.
///
/// If `stall` is `Some`, the server does not offer byte ranges. Each response
/// stops in the middle until the client disconnects, as on a slow connection.
/// The value of the duration has no effect.
pub fn serve(dir: PathBuf, stall: Option<Duration>) -> SocketAddr {
    serve_noting(dir, stall).0
}

/// Serves the files in the same way as [`serve`], and also returns the paths
/// that clients request.
pub fn serve_noting(dir: PathBuf, stall: Option<Duration>) -> (SocketAddr, Asked) {
    let (addr, asked, _) = serve_all(dir, stall.map(|_| Stall::TillGone), None);
    (addr, asked)
}

/// Serves the files in the same way as [`serve`], and lets `made` replace some
/// of them.
///
/// `made` gets the path of each request. If it returns bytes, the server sends
/// them and not the file. Use it for a live stream, whose playlists change.
pub fn serve_made(
    dir: PathBuf,
    made: impl Fn(&str) -> Option<Vec<u8>> + Send + Sync + 'static,
) -> SocketAddr {
    serve_all(dir, None, Some(Arc::new(made))).0
}

/// Serves the files in the same way as [`serve`], but each response stops in
/// the middle until you open the returned gate.
pub fn serve_stalling(dir: PathBuf) -> (SocketAddr, Arc<Gate>) {
    let gate = Arc::new(Gate::default());
    let (addr, _, _) = serve_all(dir, Some(Stall::Till(gate.clone())), None);
    (addr, gate)
}

/// Serves the files in the same way as [`serve`], and returns a [`Hold`] that
/// can leave a request without an answer.
pub fn serve_holding(dir: PathBuf) -> (SocketAddr, Arc<Hold>) {
    let (addr, _, hold) = serve_all(dir, None, None);
    (addr, hold)
}

fn serve_all(
    dir: PathBuf,
    stall: Option<Stall>,
    made: Option<Made>,
) -> (SocketAddr, Asked, Arc<Hold>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (asked, hold) = (Asked::default(), Arc::new(Hold::default()));
    let (noting, holding) = (asked.clone(), hold.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let dir = dir.clone();
            let (noting, holding) = (noting.clone(), holding.clone());
            let (stall, made) = (stall.clone(), made.clone());
            std::thread::spawn(move || {
                respond(stream, &dir, stall, made.as_ref(), &noting, &holding);
            });
        }
    });
    (addr, asked, hold)
}

/// The way to end a response that does not state its length.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsized {
    /// The response has chunks, and an empty chunk ends it.
    Chunked,
    /// The server closes the connection.
    Closed,
    /// The response has chunks, but the server stops after half of the file,
    /// without the last chunk.
    BrokenOff,
}

/// Serves the files without a length, and returns the paths that clients
/// request.
///
/// Each response contains the whole file, also if the client requested a
/// range. `ends` selects how a response ends. If `ranges` is `true`, the
/// server says that it accepts ranges, although it does not.
///
/// # Panics
///
/// Panics if the server cannot start.
pub fn serve_unsized(dir: PathBuf, ends: Unsized, ranges: bool) -> (SocketAddr, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let asked = Asked::default();
    let noting = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (dir, noting) = (dir.clone(), noting.clone());
            // Its client may go before it's all sent.
            std::thread::spawn(move || respond_unsized(stream, &dir, ends, ranges, &noting).ok());
        }
    });
    (addr, asked)
}

fn respond_unsized(
    mut stream: TcpStream,
    dir: &Path,
    ends: Unsized,
    ranges: bool,
    asked: &Asked,
) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let request = lines.next().transpose()?.unwrap_or_default();
    while lines.next().transpose()?.is_some_and(|l| !l.is_empty()) {}
    let path = request.split_whitespace().nth(1).unwrap_or("/");
    asked.lock().unwrap().push(path.to_owned());
    let body = std::fs::read(dir.join(path.trim_start_matches('/')))?;
    let offered = if ranges {
        "Accept-Ranges: bytes\r\n"
    } else {
        ""
    };
    if ends == Unsized::Closed {
        write!(
            stream,
            "HTTP/1.1 200 OK\r\n{offered}Connection: close\r\n\r\n"
        )?;
        return stream.write_all(&body);
    }
    write!(
        stream,
        "HTTP/1.1 200 OK\r\n{offered}Transfer-Encoding: chunked\r\n\r\n"
    )?;
    let (first, rest) = body.split_at(body.len() / 2);
    write!(stream, "{:x}\r\n", first.len())?;
    stream.write_all(first)?;
    if ends == Unsized::BrokenOff {
        return write!(stream, "\r\n");
    }
    write!(stream, "\r\n{:x}\r\n", rest.len())?;
    stream.write_all(rest)?;
    write!(stream, "\r\n0\r\n\r\n")
}

/// Serves the files in `dir` only whole, and returns the paths that clients
/// request.
///
/// Each response states its length and contains the whole file, also if the
/// client requested a range.
///
/// # Panics
///
/// Panics if the server cannot start.
pub fn serve_whole(dir: PathBuf) -> (SocketAddr, Asked) {
    serve_whole_breaking_off(dir, 0)
}

/// Serves the files in the same way as [`serve_whole`], but the first `breaks`
/// responses break off in the middle.
pub fn serve_whole_breaking_off(dir: PathBuf, breaks: usize) -> (SocketAddr, Asked) {
    let gate = Arc::new(Gate::default());
    gate.open();
    serve_whole_till(dir, gate, breaks)
}

/// Serves the files in the same way as [`serve_whole`], but each response
/// stops in the middle until you open the returned gate.
pub fn serve_whole_stalling(dir: PathBuf) -> (SocketAddr, Asked, Arc<Gate>) {
    let gate = Arc::new(Gate::default());
    let (addr, asked) = serve_whole_till(dir, gate.clone(), 0);
    (addr, asked, gate)
}

fn serve_whole_till(dir: PathBuf, gate: Arc<Gate>, breaks: usize) -> (SocketAddr, Asked) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let asked = Asked::default();
    let noting = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (dir, noting, gate) = (dir.clone(), noting.clone(), gate.clone());
            // Its client may go before it's all sent.
            std::thread::spawn(move || respond_whole(stream, &dir, &noting, &gate, breaks).ok());
        }
    });
    (addr, asked)
}

fn respond_whole(
    mut stream: TcpStream,
    dir: &Path,
    asked: &Asked,
    gate: &Gate,
    breaks: usize,
) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let request = lines.next().transpose()?.unwrap_or_default();
    while lines.next().transpose()?.is_some_and(|l| !l.is_empty()) {}
    let path = request.split_whitespace().nth(1).unwrap_or("/");
    let asked = {
        let mut asked = asked.lock().unwrap();
        asked.push(path.to_owned());
        asked.len()
    };
    let body = std::fs::read(dir.join(path.trim_start_matches('/')))?;
    let length = body.len();
    write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n"
    )?;
    let (first, rest) = body.split_at(length / 2);
    stream.write_all(first)?;
    gate.pass();
    if asked > breaks {
        stream.write_all(rest)?;
    }
    Ok(())
}

/// Serves `file` at each path, and accepts byte ranges, but the first response
/// breaks off after the first `share` of the file, from 0 to 1. Each response
/// states its length. Returns the first byte that each request asks for.
///
/// # Panics
///
/// Panics if the server cannot start.
pub fn serve_breaking_off(file: PathBuf, share: f64) -> (SocketAddr, Arc<Mutex<Vec<usize>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let noting = asked.clone();
    std::thread::spawn(move || {
        let body = std::fs::read(file).unwrap();
        let mut ends = (body.len() as f64 * share) as usize;
        for mut stream in listener.incoming().flatten() {
            let from = asked_from(&stream).min(body.len());
            noting.lock().unwrap().push(from);
            let (last, length) = (body.len() - 1, body.len() - from);
            let head = format!(
                "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\n\
                 Content-Range: bytes {from}-{last}/{}\r\nContent-Length: {length}\r\n\
                 Connection: close\r\n\r\n",
                body.len()
            );
            // Its client may go before it's all sent.
            stream.write_all(head.as_bytes()).ok();
            stream.write_all(&body[from..ends.max(from)]).ok();
            ends = body.len();
        }
    });
    (addr, asked)
}

/// The first byte that the request on `stream` asks for, which is read to its
/// end.
fn asked_from(stream: &TcpStream) -> usize {
    let lines = BufReader::new(stream).lines().map_while(Result::ok);
    lines
        .take_while(|line| !line.is_empty())
        .filter_map(|line| {
            let range = line.strip_prefix("Range: bytes=")?;
            range.split('-').next()?.parse().ok()
        })
        .last()
        .unwrap_or(0)
}

/// Serves `parts` as a live stream that breaks off after each of them: each
/// client gets the next one. No response has a length. After the last part,
/// the server keeps the connection open without data.
///
/// # Panics
///
/// Panics if the server cannot start.
pub fn serve_live_parts(parts: Vec<Vec<u8>>) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let last = parts.len().saturating_sub(1);
        for (at, part) in parts.into_iter().enumerate() {
            let (mut stream, _) = listener.accept().unwrap();
            asked_from(&stream);
            // Its client may go before it's all sent.
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nConnection: close\r\n\r\n",
                )
                .ok();
            stream.write_all(&part).ok();
            if at == last {
                let _ = stream.read(&mut [0; 1]);
            }
        }
    });
    addr
}

/// Serves the first `share` of `file`, from 0 to 1, to the first client, and
/// is then gone. Later connections are refused.
///
/// The response states the length of the whole file, but the server does not
/// accept byte ranges. With a share below 1, it is a server that crashes.
///
/// # Panics
///
/// Panics if the server cannot start.
pub fn serve_once(file: PathBuf, share: f64) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let body = std::fs::read(file).unwrap();
        let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
        while lines
            .next()
            .is_some_and(|line| line.is_ok_and(|line| !line.is_empty()))
        {}
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
        // Its client may go before that.
        stream.write_all(head.as_bytes()).ok();
        let sent = (body.len() as f64 * share) as usize;
        stream.write_all(&body[..sent]).ok();
        // Gone before its client learns that no more comes.
        drop(listener);
    });
    addr
}

/// A control that leaves one request without an answer, as a server that no
/// longer responds does. [`serve_holding`] creates it.
#[derive(Default)]
pub struct Hold {
    /// The path the next request for is held, and whether one is.
    state: Mutex<(Option<String>, bool)>,
    changed: std::sync::Condvar,
}

impl Hold {
    /// Leaves the next request for `path` without an answer, until the client
    /// disconnects.
    pub fn hold_next(&self, path: &str) {
        *self.state.lock().unwrap() = (Some(path.to_owned()), false);
    }

    /// Waits at most `within` for the request to arrive, and returns `true` if
    /// it did.
    pub fn held(&self, within: Duration) -> bool {
        let state = self.state.lock().unwrap();
        let (state, _) = self
            .changed
            .wait_timeout_while(state, within, |(_, held)| !*held)
            .unwrap();
        state.1
    }

    /// Whether a request for `path` is to be held: once. A test
    /// waiting for it to be (`testing::until`) looks again then.
    fn holds(&self, path: &str) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.0.as_deref() != Some(path) {
            return false;
        }
        *state = (None, true);
        self.changed.notify_all();
        crate::testing::changed();
        true
    }
}

/// Serves `file` as a live stream for each path, and returns the address of
/// the server.
///
/// The response has no length. The server sends the file evenly over this
/// number of seconds, and then keeps the connection open without data.
pub fn serve_live(file: PathBuf, seconds: f64) -> SocketAddr {
    serve_live_on(file, seconds, Time::System)
}

/// Serves `file` in the same way as [`serve_live`], with the clock `time`. A
/// test can control that clock.
///
/// # Panics
///
/// Panics if the server cannot start.
pub fn serve_live_on(file: PathBuf, seconds: f64, time: Time) -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (file, time) = (file.clone(), time.clone());
            std::thread::spawn(move || stream_live(stream, &file, seconds, &time));
        }
    });
    addr
}

fn stream_live(mut stream: TcpStream, file: &Path, seconds: f64, time: &Time) {
    const CHUNKS: usize = 100;
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut line = String::new();
    while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
        line.clear();
    }
    let body = std::fs::read(file).unwrap();
    let header = b"HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nConnection: close\r\n\r\n";
    let _ = stream.write_all(header);
    let pause = Duration::from_secs_f64(seconds / CHUNKS as f64);
    let mut due = time.now();
    for chunk in body.chunks(body.len().div_ceil(CHUNKS)) {
        if stream.write_all(chunk).is_err() {
            return;
        }
        due += pause;
        time.sleep_until(due);
    }
    let _ = reader.read(&mut [0; 1]);
}

/// The content type a web server gives `body`, served at `path`: an HLS
/// playlist's to one, whatever its address, and a video file's by its
/// extension; none for anything else.
fn content_type(path: &str, body: &[u8]) -> Option<&'static str> {
    if body
        .strip_prefix("\u{feff}".as_bytes())
        .unwrap_or(body)
        .starts_with(b"#EXTM3U")
    {
        return Some("application/vnd.apple.mpegurl");
    }
    let path = path.split('?').next().unwrap_or_default();
    match path.rsplit_once('.').map(|(_, extension)| extension) {
        Some("mp4" | "m4s" | "m4v") => Some("video/mp4"),
        Some("ts") => Some("video/mp2t"),
        _ => None,
    }
}

fn respond(
    mut stream: TcpStream,
    dir: &Path,
    stall: Option<Stall>,
    made: Option<&Made>,
    asked: &Asked,
    hold: &Hold,
) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request = String::new();
    if reader.read_line(&mut request).is_err() {
        return;
    }
    let mut start = 0;
    let mut line = String::new();
    while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
        if let Some(range) = line.to_ascii_lowercase().strip_prefix("range: bytes=") {
            start = range
                .split('-')
                .next()
                .and_then(|n| n.trim().parse().ok())
                .unwrap_or(0);
        }
        line.clear();
    }
    let path = request.split_whitespace().nth(1).unwrap_or("/");
    asked.lock().unwrap().push(path.to_owned());
    // A test waiting for it to be asked for looks again.
    crate::testing::changed();
    if hold.holds(path) {
        // Till the client goes.
        let _ = reader.read(&mut [0; 1]);
        return;
    }
    let body = made.and_then(|made| made(path));
    let body = body.or_else(|| std::fs::read(dir.join(path.trim_start_matches('/'))).ok());
    let Some(body) = body else {
        let _ = stream
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    };
    let len = body.len();
    let typed = content_type(path, &body)
        .map_or_else(String::new, |kind| format!("Content-Type: {kind}\r\n"));
    let header = if stall.is_some() {
        format!("HTTP/1.1 200 OK\r\n{typed}Content-Length: {len}\r\nConnection: close\r\n\r\n")
    } else if start > 0 {
        if start >= len {
            let _ = stream.write_all(format!("HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{len}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes());
            return;
        }
        format!(
            "HTTP/1.1 206 Partial Content\r\n{typed}Accept-Ranges: bytes\r\nContent-Range: bytes {start}-{}/{len}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            len - 1,
            len - start
        )
    } else {
        format!(
            "HTTP/1.1 200 OK\r\n{typed}Accept-Ranges: bytes\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n"
        )
    };
    let body = if stall.is_some() {
        &body[..]
    } else {
        &body[start..]
    };
    let _ = stream.write_all(header.as_bytes());
    let (first, rest) = body.split_at(if stall.is_some() {
        body.len() / 2
    } else {
        body.len()
    });
    let _ = stream.write_all(first);
    if let Some(stall) = stall {
        let _ = stream.flush();
        let address = stream.local_addr().map(|address| address.to_string());
        let _holding = address.map(crate::testing::HoldingBack::new);
        match stall {
            Stall::TillGone => {
                let _ = reader.read(&mut [0; 1]);
                return;
            }
            Stall::Till(gate) => gate.pass(),
        }
    }
    let _ = stream.write_all(rest);
}
