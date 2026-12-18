//! What the tests share: a folder of a test's own, and an HTTP server.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use network::lock;
use url::Url;

use crate::kept::Folder;

/// A folder of a test's own, gone once it's dropped.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "playcast-tests-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        Self(path)
    }

    /// What PlayCast keeps its files in, here.
    pub fn folder(&self) -> Folder {
        Folder::at(&self.0)
    }

    /// The file `name` in it.
    pub fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// An HTTP server on this computer's loopback, for tests: it answers each
/// path with what it's given, in the range asked for, and keeps what it
/// was asked. It's gone once dropped.
pub struct Served {
    address: SocketAddr,
    state: Arc<Mutex<Asked>>,
    gone: Arc<AtomicBool>,
}

/// What a path answers.
#[derive(Clone)]
pub struct Answer {
    pub status: u16,
    pub kind: &'static str,
    pub body: Arc<Vec<u8>>,
    /// Whether it says how long it is and takes ranges; a stream does
    /// neither.
    pub ranged: bool,
}

impl Answer {
    /// A playlist.
    pub fn playlist(text: &str) -> Self {
        Self {
            status: 200,
            kind: "application/vnd.apple.mpegurl",
            body: Arc::new(text.as_bytes().to_vec()),
            ranged: true,
        }
    }

    /// `bytes` of media: answers cloned share them.
    pub fn media(bytes: usize) -> Self {
        Self {
            status: 200,
            kind: "video/mp4",
            body: Arc::new(vec![0; bytes]),
            ranged: true,
        }
    }

    /// No body, with `status`.
    pub fn status(status: u16) -> Self {
        Self {
            status,
            kind: "text/plain",
            body: Arc::default(),
            ranged: true,
        }
    }
}

#[derive(Default)]
struct Asked {
    answers: HashMap<String, Answer>,
    /// Each path asked, and the range asked of it.
    asked: Vec<(String, Option<String>)>,
}

impl Served {
    pub fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let state = Arc::new(Mutex::new(Asked::default()));
        let gone = Arc::new(AtomicBool::new(false));
        let serving = Arc::clone(&state);
        let going = Arc::clone(&gone);
        thread::spawn(move || {
            for stream in listener.incoming() {
                if going.load(Ordering::Relaxed) {
                    return;
                }
                let Ok(stream) = stream else { continue };
                let serving = Arc::clone(&serving);
                thread::spawn(move || answer(stream, &serving));
            }
        });
        Self {
            address,
            state,
            gone,
        }
    }

    /// Its URL for `path`.
    pub fn url(&self, path: &str) -> Url {
        Url::parse(&format!("http://{}/{path}", self.address)).unwrap()
    }

    /// Answer `path` with `answer`.
    pub fn answer(&self, path: &str, answer: Answer) {
        lock(&self.state).answers.insert(format!("/{path}"), answer);
    }

    /// The paths asked, in turn, and the range asked of each.
    pub fn asked(&self) -> Vec<(String, Option<String>)> {
        lock(&self.state).asked.clone()
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        self.gone.store(true, Ordering::Relaxed);
        // Wakes it to find it's gone.
        let _ = TcpStream::connect(self.address);
    }
}

/// Answer what `stream` asks, then close it.
fn answer(stream: TcpStream, state: &Mutex<Asked>) {
    let mut reading = BufReader::new(&stream);
    let mut line = String::new();
    if reading.read_line(&mut line).is_err() {
        return;
    }
    let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
    let mut range = None;
    loop {
        let mut header = String::new();
        if reading.read_line(&mut header).unwrap_or(0) == 0 || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("range")
        {
            range = Some(value.trim().to_owned());
        }
    }
    let answer = {
        let mut state = lock(state);
        state.asked.push((path.clone(), range.clone()));
        state.answers.get(&path).cloned()
    };
    let answer = answer.unwrap_or(Answer::status(404));
    let whole = answer.body.len();
    let asked = range
        .filter(|_| answer.ranged && answer.status == 200)
        .and_then(|range| {
            let (first, last) = range.strip_prefix("bytes=")?.split_once('-')?;
            let first: usize = first.parse().ok()?;
            let last = match last {
                "" => whole.checked_sub(1)?,
                last => last.parse::<usize>().ok()?.min(whole.checked_sub(1)?),
            };
            (first <= last).then_some((first, last))
        });
    let mut head = String::new();
    let body = match asked {
        Some((first, last)) => {
            head.push_str("HTTP/1.1 206 Partial Content\r\n");
            head.push_str(&format!("Content-Range: bytes {first}-{last}/{whole}\r\n"));
            &answer.body[first..=last]
        }
        None => {
            head.push_str(&format!("HTTP/1.1 {} Answered\r\n", answer.status));
            &answer.body[..]
        }
    };
    head.push_str(&format!("Content-Type: {}\r\n", answer.kind));
    if answer.ranged {
        head.push_str(&format!(
            "Content-Length: {}\r\nAccept-Ranges: bytes\r\n",
            body.len()
        ));
    }
    head.push_str("Connection: close\r\n\r\n");
    let mut writing = &stream;
    // One that stops reading, as a fetch of a range does, is let go.
    let _ = writing.write_all(head.as_bytes());
    let _ = writing.write_all(body);
}
