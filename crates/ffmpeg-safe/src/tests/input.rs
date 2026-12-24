use std::ffi::CStr;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

use ffmpeg_next::format::context::Input;
use ffmpeg_next::{Dictionary, ffi, format};

use super::{
    FILE_PROTOCOLS, NETWORK_PROTOCOLS, forget_length, input_file, input_file_with, input_stream,
    network_options,
};
use crate::tag;

/// A fixture of the workspace's.
fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// A folder of the test's own, removed as it ends.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("ffmpeg-safe-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    /// An HLS playlist in it, of the one segment at `segment`.
    fn playlist(&self, segment: &str) -> PathBuf {
        let path = self.0.join("list.m3u8");
        fs::write(&path, playlist(segment)).unwrap();
        path
    }
}

/// An HLS playlist of the one segment at `segment`.
fn playlist(segment: &str) -> String {
    playlist_of(&[segment])
}

/// An HLS playlist of `segments`, in order.
fn playlist_of(segments: &[&str]) -> String {
    let mut list = String::from("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:10\n");
    for segment in segments {
        list.push_str(&format!("#EXTINF:10,\n{segment}\n"));
    }
    list + "#EXT-X-ENDLIST\n"
}

impl Drop for Folder {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn opens_a_file() {
    let input = input_file(&fixture("clip.mp4")).expect("the fixture");
    assert!(input.streams().count() > 0);
}

/// A port on this Mac that counts who connects, each cut off at once, so
/// what connects fails rather than waits.
struct Watched {
    port: u16,
    connected: Arc<AtomicUsize>,
}

impl Watched {
    fn new() -> Self {
        let listening = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listening.local_addr().unwrap().port();
        let connected = Arc::new(AtomicUsize::new(0));
        let counting = Arc::clone(&connected);
        thread::spawn(move || {
            for stream in listening.incoming() {
                counting.fetch_add(1, Ordering::SeqCst);
                drop(stream);
            }
        });
        Self { port, connected }
    }

    fn connected(&self) -> usize {
        self.connected.load(Ordering::SeqCst)
    }
}

/// Options letting what's opened reach the network.
fn to_the_network() -> Dictionary<'static> {
    let mut options = Dictionary::new();
    options.set("protocol_whitelist", "file,http,tcp");
    options
}

#[test]
fn a_playlist_on_disk_reaches_no_network() {
    let watched = Watched::new();
    let folder = Folder::new("network");
    let list = folder.playlist(&format!("http://127.0.0.1:{}/segment.ts", watched.port));
    assert!(input_file(&list).is_err(), "nothing to play");
    let opened = input_file_with(&list, || false, to_the_network());
    assert!(opened.is_err(), "not widened by what's asked");
    assert_eq!(watched.connected(), 0);

    // As FFmpeg opens it, asked to.
    assert!(format::input_with_dictionary(&list, to_the_network()).is_err());
    assert_eq!(watched.connected(), 1, "it would have");
}

#[test]
fn a_playlist_on_disk_plays_files_on_disk() {
    let folder = Folder::new("files");
    let segment = fixture("tune.flac");
    let list = folder.playlist(&segment.to_string_lossy());
    let input = input_file(&list).expect("the playlist");
    assert!(input.streams().count() > 0);
}

#[test]
fn a_stream_is_opened_waiting_15_seconds_and_connecting_again() {
    let options = network_options();
    let set = |key: &CStr| tag(&options, key);
    assert_eq!(set(c"rw_timeout").as_deref(), Some("15000000"));
    assert_eq!(set(c"timeout").as_deref(), Some("15000000"));
    assert_eq!(set(c"reconnect").as_deref(), Some("1"));
    assert_eq!(set(c"reconnect_streamed").as_deref(), Some("1"));
    assert_eq!(set(c"reconnect_delay_max").as_deref(), Some("5"));
    assert_eq!(set(c"rtsp_transport").as_deref(), Some("tcp"));
}

#[test]
fn a_stream_reaches_the_network_until_told_to_stop() {
    let watched = Watched::new();
    let url = format!("http://127.0.0.1:{}/stream.ts", watched.port);
    assert!(input_stream(&url, || true).is_err(), "told to stop");
    assert_eq!(watched.connected(), 0, "before connecting");
    assert!(input_stream(&url, || false).is_err(), "cut off");
    assert!(watched.connected() >= 1);
}

/// A web server on this Mac, serving files by name, each answered on a
/// connection of its own.
struct Served {
    port: u16,
}

impl Served {
    /// Serving what `files` gives, told the URL each name is at.
    fn new(files: impl FnOnce(&dyn Fn(&str) -> String) -> Vec<(&'static str, Vec<u8>)>) -> Self {
        let listening = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listening.local_addr().unwrap().port();
        let files = files(&|name| url(port, name));
        thread::spawn(move || {
            for stream in listening.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut request = BufReader::new(&stream).lines();
                let Some(Ok(asked)) = request.next() else {
                    continue;
                };
                // What's sent with it, to the line ending it.
                for line in request.by_ref() {
                    if line.map_or(true, |line| line.is_empty()) {
                        break;
                    }
                }
                let path = asked.split(' ').nth(1).unwrap_or_default().to_owned();
                let found = files.iter().find(|(name, _)| path == format!("/{name}"));
                let answer = match found {
                    Some((_, body)) => {
                        let mut answer = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .into_bytes();
                        answer.extend_from_slice(body);
                        answer
                    }
                    None => {
                        b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_vec()
                    }
                };
                stream.write_all(&answer).ok();
            }
        });
        Self { port }
    }

    /// The URL `name` is served at.
    fn url(&self, name: &str) -> String {
        url(self.port, name)
    }
}

/// The URL `name` is at, served on `port`.
fn url(port: u16, name: &str) -> String {
    format!("http://127.0.0.1:{port}/{name}")
}

#[test]
fn a_streams_playlist_plays_its_segments_over_the_network() {
    let served = Served::new(|url| {
        vec![
            ("list.m3u8", playlist(&url("tune.flac")).into_bytes()),
            ("tune.flac", fs::read(fixture("tune.flac")).unwrap()),
        ]
    });
    let input = input_stream(&served.url("list.m3u8"), || false).expect("the stream");
    assert!(plays(input));
}

/// A port on this Mac telling whoever connects `text`, as a stream
/// straight over TCP is.
fn telling(text: String) -> u16 {
    let listening = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listening.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listening.incoming() {
            stream
                .and_then(|mut stream| stream.write_all(text.as_bytes()))
                .ok();
        }
    });
    port
}

#[test]
fn a_streams_playlist_opens_no_file_on_disk() {
    let file = fixture("tune.flac").canonicalize().unwrap();
    let segment = format!("file://{}", file.display());
    let list = format!("tcp://127.0.0.1:{}/list.m3u8", telling(playlist(&segment)));
    let opened = input_stream(&list, || false);
    assert!(!opened.is_ok_and(plays), "nothing to play");

    // As FFmpeg opens it, unasked: a stream over TCP reaches anything,
    // where one over HTTP only the network.
    let unasked = format::input_with_dictionary(&list, Dictionary::new());
    assert!(plays(unasked.unwrap()), "it would have");
}

/// Whether `input` has anything to play.
fn plays(mut input: Input) -> bool {
    input.packets().next().is_some()
}

#[test]
fn ffmpeg_has_only_the_protocols_plays_opens() {
    let mut found = Vec::new();
    let mut place = ptr::null_mut();
    loop {
        // SAFETY: FFmpeg keeps its place in `place`, and names each of
        // its protocols with a string it keeps.
        let name = unsafe { ffi::avio_enum_protocols(&mut place, 0) };
        if name.is_null() {
            break;
        }
        // SAFETY: as above.
        found.push(unsafe { CStr::from_ptr(name) }.to_str().unwrap());
    }
    let streams: Vec<_> = NETWORK_PROTOCOLS.split(',').collect();
    assert!(!streams.contains(&"file"), "a stream reaches files");
    let more: Vec<_> = found
        .iter()
        .filter(|name| !FILE_PROTOCOLS.split(',').any(|file| file == **name))
        .filter(|name| !streams.contains(name))
        .collect();
    assert!(
        more.is_empty(),
        "built with {more:?} too, which nothing reaches"
    );
    for needed in [
        "file", "crypto", "data", "https", "rtmp", "rtmpt", "rtp", "udp",
    ] {
        assert!(found.contains(&needed), "built without {needed}");
    }
}

/// A web server on this Mac that keeps each connection for the next
/// request, as most do, serving files by name. Once asked for the one
/// it's gone after, it answers that, then cuts off every connection, kept
/// or new, as a server that's gone.
struct Kept {
    port: u16,
}

impl Kept {
    /// Serving what `files` gives, told the URL each name is at, gone
    /// after `last`, if any.
    fn new(
        last: Option<&'static str>,
        files: impl FnOnce(&dyn Fn(&str) -> String) -> Vec<(&'static str, Vec<u8>)>,
    ) -> Self {
        let listening = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listening.local_addr().unwrap().port();
        let files = Arc::new(files(&|name| url(port, name)));
        let gone = Arc::new(AtomicBool::new(false));
        thread::spawn(move || {
            for stream in listening.incoming() {
                let Ok(stream) = stream else { continue };
                let files = Arc::clone(&files);
                let gone = Arc::clone(&gone);
                thread::spawn(move || {
                    let mut asked = BufReader::new(&stream).lines();
                    // Each request on the connection, until it's cut off.
                    loop {
                        let Some(Ok(request)) = asked.next() else {
                            return;
                        };
                        for line in asked.by_ref() {
                            if line.map_or(true, |line| line.is_empty()) {
                                break;
                            }
                        }
                        if gone.load(Ordering::SeqCst) {
                            return;
                        }
                        let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
                        let found = files.iter().find(|(name, _)| path == format!("/{name}"));
                        let body = found.map(|(_, body)| body.as_slice()).unwrap_or_default();
                        let status = if found.is_some() {
                            "200 OK"
                        } else {
                            "404 Not Found"
                        };
                        // Gone before it answers, so what's asked after
                        // this answer finds it gone.
                        if found.is_some_and(|(name, _)| Some(*name) == last) {
                            gone.store(true, Ordering::SeqCst);
                        }
                        let mut answer = format!(
                            "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n",
                            body.len()
                        )
                        .into_bytes();
                        answer.extend_from_slice(body);
                        if (&stream).write_all(&answer).is_err() {
                            return;
                        }
                    }
                });
            }
        });
        Self { port }
    }

    /// The URL `name` is served at.
    fn url(&self, name: &str) -> String {
        url(self.port, name)
    }
}

/// How many packets `input` has, read to its end.
fn packets(mut input: Input) -> usize {
    input.packets().count()
}

/// The packets of `tune.flac` as the one segment of a stream.
fn one_segment() -> usize {
    let served = Kept::new(None, |url| {
        vec![
            ("list.m3u8", playlist(&url("a.flac")).into_bytes()),
            ("a.flac", fs::read(fixture("tune.flac")).unwrap()),
        ]
    });
    packets(input_stream(&served.url("list.m3u8"), || false).expect("the stream"))
}

/// A stream of two segments, `a.flac` and `b.flac`, each `tune.flac`,
/// from a server gone after `last`, if any.
fn two_segments(last: Option<&'static str>) -> Input {
    let served = Kept::new(last, |url| {
        let tune = fs::read(fixture("tune.flac")).unwrap();
        vec![
            (
                "list.m3u8",
                playlist_of(&[&url("a.flac"), &url("b.flac")]).into_bytes(),
            ),
            ("a.flac", tune.clone()),
            ("b.flac", tune),
        ]
    });
    input_stream(&served.url("list.m3u8"), || false).expect("the stream")
}

#[test]
fn a_streams_segments_play_over_kept_connections_to_its_end() {
    let one = one_segment();
    assert!(one > 0);
    assert!(packets(two_segments(None)) > one, "both segments play");
}

#[test]
fn a_stream_whose_server_is_gone_between_segments_ends_after_the_first() {
    let mut input = two_segments(Some("a.flac"));
    let mut read = 0;
    while input.packets().next().is_some() {
        read += 1;
    }
    assert_eq!(read, one_segment(), "the first segment, to its end");
    assert!(input.packets().next().is_none(), "nothing more");
    input.seek(0, ..).expect("a seek to the start");
    assert!(input.packets().next().is_none(), "nothing from the start");
}

#[test]
fn an_input_made_to_say_no_length_says_none_of_any_stream() {
    crate::init().unwrap();
    let mut input = input_file(&fixture("clip.mp4")).unwrap();
    assert!(input.duration() > 0);
    assert!(input.streams().all(|stream| stream.duration() > 0));
    forget_length(&mut input);
    assert_eq!(input.duration(), ffi::AV_NOPTS_VALUE);
    assert!(input.streams().count() > 1);
    assert!(
        input
            .streams()
            .all(|stream| stream.duration() == ffi::AV_NOPTS_VALUE)
    );
    forget_length(&mut input);
    assert_eq!(input.duration(), ffi::AV_NOPTS_VALUE, "again, as before");
}

#[test]
fn a_path_ffmpeg_next_cant_take_is_an_error() {
    assert!(input_file("/media/a\0b.mkv").is_err(), "a zero in it");
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt as _;
        let odd = std::ffi::OsStr::from_bytes(b"/media/clip\xff.mp4");
        assert!(input_file(odd).is_err(), "not UTF-8");
    }
}
