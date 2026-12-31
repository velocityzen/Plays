//! Helpers that the tests share: a temporary folder, an HTTP server with its
//! content, and playback states.

use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Instant;

use network::lock;
use url::Url;

use crate::buffer::{Buffer, Read};
use crate::fetch::Client;
use crate::kept::Folder;
use crate::loader::{Loader, Playback, Start};
use crate::session::Session;
use crate::speed::{Set, Speed};

/// A temporary folder for one test. It is deleted when this value is dropped.
pub struct Scratch(pub PathBuf);

impl Scratch {
    /// Picks a new path. The folder itself is not created yet.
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

    /// Returns this folder as the place for the files of PlayCast.
    pub fn folder(&self) -> Folder {
        Folder::at(&self.0)
    }

    /// Returns the path of the file `name` in this folder.
    pub fn file(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// An HTTP server on the loopback address of this computer.
///
/// It answers each path with a given answer, limited to the requested range,
/// and records the requests. The server stops when this value is dropped.
pub struct Served {
    address: SocketAddr,
    state: Arc<Mutex<Asked>>,
    gone: Arc<AtomicBool>,
}

/// The answer of the server for a path.
#[derive(Clone)]
pub struct Answer {
    /// The HTTP status.
    pub status: u16,
    /// The content type.
    pub kind: &'static str,
    /// The body.
    pub body: Arc<Vec<u8>>,
    /// Whether the server gives the length and accepts ranges. A live stream
    /// does neither.
    pub ranged: bool,
}

impl Answer {
    /// Returns an answer with the HLS playlist `text`.
    pub fn playlist(text: &str) -> Self {
        Self {
            status: 200,
            kind: "application/vnd.apple.mpegurl",
            body: Arc::new(text.as_bytes().to_vec()),
            ranged: true,
        }
    }

    /// Returns an answer with `bytes` zero bytes as media. Clones of the
    /// answer share the bytes.
    pub fn media(bytes: usize) -> Self {
        Self {
            status: 200,
            kind: "video/mp4",
            body: Arc::new(vec![0; bytes]),
            ranged: true,
        }
    }

    /// Returns an answer with the HTTP status `status` and no body.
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
    /// Starts the server on a free port.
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

    /// Returns the URL of `path` on this server.
    pub fn url(&self, path: &str) -> Url {
        Url::parse(&format!("http://{}/{path}", self.address)).unwrap()
    }

    /// Sets the answer for `path`.
    pub fn answer(&self, path: &str, answer: Answer) {
        lock(&self.state).answers.insert(format!("/{path}"), answer);
    }

    /// Runs `act`. The server does not answer requests until `act` returns.
    pub fn holding(&self, act: impl FnOnce()) {
        let _state = lock(&self.state);
        act();
    }

    /// Returns the requested paths in order, each with its requested range.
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

/// How long each segment of the streams served lasts.
const SEGMENT: f64 = 2.0;

/// Starts a server with an HLS stream of `segments` segments at `video.m3u8`.
/// Each segment lasts 2 seconds.
pub fn stream(segments: usize) -> Served {
    let served = Served::start();
    let mut playlist = String::from(
        "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:2\n#EXT-X-PLAYLIST-TYPE:VOD\n\
         #EXT-X-MAP:URI=\"init.mp4\"\n",
    );
    for at in 0..segments {
        playlist.push_str(&format!("#EXTINF:{SEGMENT:.3},\n{at}.m4s\n"));
        served.answer(&format!("{at}.m4s"), Answer::media(1_000));
    }
    playlist.push_str("#EXT-X-ENDLIST\n");
    served.answer("video.m3u8", Answer::playlist(&playlist));
    served.answer("init.mp4", Answer::media(1_000));
    served
}

/// Returns `true` if all media of `session` is loaded and playback does not
/// wait.
pub fn loaded(session: &Session) -> bool {
    session
        .playback
        .as_ref()
        .is_some_and(|playback| playback.to_end && !playback.playhead.waiting)
}

/// Returns the state of a player with everything loaded.
///
/// `duration` and `position` are in seconds. Playback continues from
/// `position` at `rate`, starting at `now`.
pub fn playback(duration: f64, position: f64, rate: f64, now: Instant) -> Playback {
    let url = Url::parse("http://192.0.2.1/video.m3u8").unwrap();
    let set = Set {
        speed: Speed::Unlimited,
        cut: false,
    };
    let start = Start::Seconds(position);
    let mut playback = Loader::new(Client::default(), url, start, rate, None, set, now).playback();
    playback.duration = Some(duration);
    playback.to_end = true;
    playback.playhead.waiting = false;
    playback
}

/// A film whose parts have different bit rates. It has times and byte
/// positions, but no content.
pub struct Film {
    /// Where each part ends, in seconds and in bytes.
    ends: Vec<(f64, u64)>,
}

impl Film {
    /// Creates a film from `parts`, each with a duration in seconds and a
    /// number of bytes.
    pub fn of(parts: &[(f64, u64)]) -> Self {
        let mut end = (0.0, 0);
        let ends = parts.iter().map(|&(seconds, bytes)| {
            end = (end.0 + seconds, end.1 + bytes);
            end
        });
        Self {
            ends: ends.collect(),
        }
    }

    /// Returns the duration in seconds.
    pub fn duration(&self) -> f64 {
        self.ends.last().unwrap().0
    }

    /// Returns the length in bytes.
    pub fn bytes(&self) -> u64 {
        self.ends.last().unwrap().1
    }

    /// The parts, each by where it starts and where it ends.
    fn parts(&self) -> impl Iterator<Item = ((f64, u64), (f64, u64))> {
        let starts = std::iter::once((0.0, 0)).chain(self.ends.iter().copied());
        starts.zip(self.ends.iter().copied())
    }

    /// Returns the time at which the byte at position `byte` plays, in
    /// seconds.
    pub fn time(&self, byte: u64) -> f64 {
        let (from, to) = self.parts().find(|(_, to)| byte <= to.1).unwrap();
        from.0 + (byte - from.1) as f64 / (to.1 - from.1) as f64 * (to.0 - from.0)
    }

    /// Returns the position of the byte that plays at `time`, in seconds.
    pub fn byte(&self, time: f64) -> u64 {
        let (from, to) = self.parts().find(|(_, to)| time <= to.0).unwrap();
        from.1 + ((time - from.0) / (to.0 - from.0) * (to.1 - from.1) as f64) as u64
    }
}

/// A stand-in for the decoder of a file, which runs on the thread of the test.
///
/// It reads a [`Film`] from a buffer, up to one second ahead of the playback
/// position.
pub struct Decoder {
    film: Film,
    seeks: u64,
    /// The byte position of the next read.
    pub at: u64,
}

impl Decoder {
    /// Creates a decoder that reads `film` from `buffer`, starting at the time
    /// `to` in seconds. `seeks` is the seek count that it works for.
    pub fn start(buffer: &Buffer, film: Film, seeks: u64, to: f64) -> Self {
        buffer.set_decodes(true);
        let at = film.byte(to);
        Self { film, seeks, at }
    }

    /// Continues at the time `to` in seconds, for the seek count `seeks`.
    pub fn seek(&mut self, seeks: u64, to: f64) {
        self.seeks = seeks;
        self.at = self.film.byte(to);
    }

    /// Reads the bytes in the buffer up to one second after `position`.
    /// Returns `true` if it read any.
    pub fn go_on(&mut self, buffer: &Buffer, position: f64) -> bool {
        let mut piece = [0; 32 * 1024];
        let mut decoded = false;
        while self.film.time(self.at) < position + 1.0 {
            match buffer.read(self.at, &mut piece) {
                Some(Read::Bytes(count)) => {
                    self.at += count as u64;
                    buffer.set_decoded_to(self.seeks, self.film.time(self.at));
                    decoded = true;
                }
                Some(Read::End | Read::Interrupted) => {
                    buffer.skip_seek_output(self.seeks);
                    break;
                }
                None => break,
            }
        }
        decoded
    }
}

/// Returns the path of the test file `name` in the folder `ignore/`.
///
/// The folder holds test files of other projects. If the file is missing, this
/// reports that the test is skipped and returns `None`.
pub fn ignored(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../ignore")
        .join(name);
    let there = path.is_file();
    if !there {
        test_skipped::skip(
            test_skipped::Need::Assets,
            &format!("{name} isn't in ignore"),
        );
    }
    there.then_some(path)
}

/// The clip of the Plays tests, served over TLS as Plays serves it to another
/// Plays.
pub struct Sent {
    _server: stream_server::Server,
    /// The URL of the clip.
    pub url: Url,
    /// The certificate of the server, as PEM text.
    pub certificate: String,
}

impl Sent {
    /// Starts the server.
    pub fn start() -> Self {
        let local = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let mut server = stream_server::testing::server(local);
        let file = stream_server::Source::File(Self::file());
        let request = stream_server::CastRequest::new(file, stream_server::Profile::player());
        let cast = server.add(request, local).expect("it casts");
        let url = cast.url();
        let certificate = cast.certificate_of(&url).expect("over TLS").to_owned();
        Self {
            _server: server,
            url: Url::parse(&url).expect("a URL"),
            certificate,
        }
    }

    /// Returns the path of the clip.
    pub fn file() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip.mp4")
    }
}

/// A file that the stream server serves as for an Apple TV 4K.
///
/// It is an HLS stream with segments in fragmented MP4. It has lighter
/// versions if this computer has a hardware encoder for them.
pub struct Cast {
    _server: stream_server::Server,
    client: crate::fetch::Client,
    /// The URL of the master playlist.
    pub url: Url,
    /// The parsed master playlist.
    pub master: crate::loader::Master,
}

impl Cast {
    /// Serves the file at `path`. `subtitles` is the index of the subtitle
    /// track to include.
    pub fn of(path: PathBuf, subtitles: Option<usize>) -> Self {
        use stream_server::{
            CastRequest, Hdr, Profile, Segments, Source, SubtitleSource, VideoCodec,
        };
        let local = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let mut server = stream_server::testing::server(local);
        let profile = Profile {
            files: Vec::new(),
            hls: Some(Segments::Fmp4),
            video: vec![VideoCodec::H264, VideoCodec::Hevc],
            max_bit_depth: 10,
            hdr: vec![Hdr::Hdr10, Hdr::Hlg, Hdr::DolbyVision],
            dolby_vision: Some(vec![5, 8]),
            ..Profile::default()
        };
        let mut request = CastRequest::new(Source::File(path), profile);
        request.subtitles = subtitles.map(SubtitleSource::Track);
        let cast = server.add(request, local).expect("it casts");
        let url = Url::parse(&cast.url()).expect("a URL");
        let client = crate::fetch::Client::default();
        let text = String::from_utf8(get(&client, &url)).expect("a playlist");
        let master = crate::loader::Master::read(&text, &url).expect("a master playlist");
        Self {
            _server: server,
            client,
            url,
            master,
        }
    }

    /// Fetches the media playlist of the version with the index `version`. The
    /// lightest version is first.
    pub fn media(&self, version: usize) -> hls::MediaPlaylist {
        let url = &self.master.versions[version].url;
        let text = String::from_utf8(get(&self.client, url)).expect("a playlist");
        crate::loader::read_media(&text, url, &self.master.variables).expect("a media playlist")
    }

    /// Fetches the segments `which` of the version with the index `version`,
    /// in the form that the loader stores.
    pub fn segments(
        &self,
        version: usize,
        which: std::ops::Range<usize>,
    ) -> Vec<crate::buffer::Segment> {
        let media = self.media(version);
        let init = crate::loader::init_of(&media).map(|init| Arc::new(get(&self.client, init)));
        let mut start = 0.0;
        let mut segments = Vec::new();
        for (index, segment) in media.segments.iter().enumerate() {
            if which.contains(&index) {
                segments.push(crate::buffer::Segment {
                    name: crate::fetch::name(&segment.url),
                    version,
                    start,
                    duration: segment.duration,
                    init: init.clone(),
                    bytes: get(&self.client, &segment.url),
                    last: media.ended && index + 1 == media.segments.len(),
                });
            }
            start += segment.duration;
        }
        segments
    }

    /// Fetches the WebVTT text of each subtitle segment.
    pub fn cues(&self) -> Vec<String> {
        let Some(subtitles) = &self.master.subtitles else {
            return Vec::new();
        };
        let text = String::from_utf8(get(&self.client, subtitles)).expect("a playlist");
        let variables = &self.master.variables;
        let media =
            crate::loader::read_media(&text, subtitles, variables).expect("a media playlist");
        media
            .segments
            .iter()
            .map(|cue| String::from_utf8_lossy(&get(&self.client, &cue.url)).into_owned())
            .collect()
    }
}

/// All of `url`.
fn get(client: &crate::fetch::Client, url: &Url) -> Vec<u8> {
    let mut body = client.open(url, None).expect("it's fetched");
    let mut bytes = Vec::new();
    loop {
        let piece = body.piece().expect("it's read");
        if piece.is_empty() {
            return bytes;
        }
        bytes.extend_from_slice(&piece);
    }
}
