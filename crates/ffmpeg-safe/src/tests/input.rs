use std::ffi::{CStr, OsStr};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

use ffmpeg_next::format::context::{Input, StreamIo};
use ffmpeg_next::util::error::{ECONNREFUSED, EINVAL, ENOENT};
use ffmpeg_next::{Dictionary, Error, ffi, format};

use super::{
    FILE_PROTOCOLS, NETWORK_PROTOCOLS, can_seek, forget_length, input_file, input_file_with,
    input_stream, network_options, read_error, read_only, read_packet,
};
use crate::connection::{RECONNECT, option};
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
fn only_the_stream_asked_for_is_read() {
    let streams = |only: Option<usize>| {
        let mut input = input_file(&fixture("clip.mp4")).unwrap();
        // Lets go of what was read as it opened.
        input.seek(0, ..).unwrap();
        if let Some(only) = only {
            read_only(&mut input, only);
        }
        let mut read = Vec::new();
        for (stream, _) in input.packets() {
            read.push(stream.index());
        }
        read
    };
    let count = |read: &[usize], of| read.iter().filter(|&&stream| stream == of).count();
    let all = streams(None);
    let sound = streams(Some(1));
    assert!(count(&all, 0) > 0 && count(&all, 1) > 0);
    assert_eq!(count(&sound, 0), 0);
    assert_eq!(count(&sound, 1), count(&all, 1), "all of it");
    // Of a stream it doesn't have, there's nothing to read.
    assert_eq!(streams(Some(9)), []);
}

/// Told another stream, it reads that one again, passed over before.
#[test]
fn a_stream_passed_over_can_be_read_again() {
    let mut input = input_file(&fixture("clip.mp4")).unwrap();
    input.seek(0, ..).unwrap();
    read_only(&mut input, 1);
    read_only(&mut input, 0);
    let mut read = input.packets().map(|(stream, _)| stream.index());
    assert_eq!(read.next(), Some(0));
    assert!(read.all(|stream| stream == 0));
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
    assert!(input_stream(&url, None, || true).is_err(), "told to stop");
    assert_eq!(watched.connected(), 0, "before connecting");
    assert!(input_stream(&url, None, || false).is_err(), "cut off");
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
    let input = input_stream(&served.url("list.m3u8"), None, || false).expect("the stream");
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
    let opened = input_stream(&list, None, || false);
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
    packets(input_stream(&served.url("list.m3u8"), None, || false).expect("the stream"))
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
    input_stream(&served.url("list.m3u8"), None, || false).expect("the stream")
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

/// Why the file at `path` won't open.
fn refused(path: impl AsRef<Path>) -> Error {
    input_file(path.as_ref()).map(|_| ()).unwrap_err()
}

/// Names as Linux keeps them, any bytes: macOS's own disks refuse a name
/// that isn't UTF-8.
#[cfg(target_os = "linux")]
#[test]
fn opens_a_file_whatever_the_bytes_of_its_name() {
    let folder = Folder::new("names");
    let names: [&[u8]; 4] = [
        b"clip\xff.mp4",
        b"caf\xe9.mp4",
        // A character cut short, then none at all.
        b"\xe2\x82.mp4",
        b"\xfe\xff",
    ];
    for name in names {
        let path = folder.0.join(OsStr::from_bytes(name));
        fs::copy(fixture("clip.mp4"), &path).unwrap();
        assert!(input_file(&path).is_ok_and(plays), "{path:?}");
    }
    // Not taken for one whose name is alike but for such bytes.
    let alike = folder.0.join(OsStr::from_bytes(b"clip\xfe.mp4"));
    assert_eq!(refused(alike), Error::Other { errno: ENOENT });

    // Nor is what's in a folder of such a name out of reach.
    let inside = folder.0.join(OsStr::from_bytes(b"films\xff"));
    fs::create_dir(&inside).unwrap();
    fs::copy(fixture("clip.mp4"), inside.join("clip.mp4")).unwrap();
    assert!(input_file(&inside.join("clip.mp4")).is_ok_and(plays));
}

/// The disk says there's none, asked by that name, on macOS too.
#[test]
fn a_file_that_isnt_there_is_not_found_whatever_its_name() {
    let folder = Folder::new("gone");
    for name in ["gone.mp4".as_bytes(), b"gone\xff.mp4"] {
        let path = folder.0.join(OsStr::from_bytes(name));
        assert_eq!(refused(&path), Error::Other { errno: ENOENT }, "{path:?}");
    }
}

#[test]
fn a_path_with_a_zero_in_it_is_refused() {
    // Not opened by what comes before the zero, a file that's there.
    let mut cut = fixture("clip.mp4").into_os_string();
    cut.push("\0.mp4");
    for path in [Path::new(&cut), Path::new("\0")] {
        assert_eq!(refused(path), Error::Other { errno: EINVAL }, "{path:?}");
    }
    let odd = OsStr::from_bytes(b"/media/clip\xff\0.mp4");
    assert_eq!(refused(odd), Error::Other { errno: EINVAL });
}

/// Whatever a URL's bytes, one that can't be opened is told so.
#[test]
fn a_url_with_a_zero_in_it_or_that_isnt_text_is_refused() {
    let opened = |url: &[u8]| input_stream(Path::new(OsStr::from_bytes(url)), None, || false).err();
    for url in [&b"http://127.0.0.1/clip.mp4\0"[..], b"\0"] {
        assert_eq!(opened(url), Some(Error::Other { errno: EINVAL }));
    }
    // To a port nothing listens at.
    let port = TcpListener::bind(("127.0.0.1", 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let mut url = format!("http://127.0.0.1:{port}/").into_bytes();
    url.extend(b"clip\xff.mp4");
    assert_eq!(
        opened(&url),
        Some(Error::Other {
            errno: ECONNREFUSED
        })
    );
}

#[test]
fn a_file_opens_with_the_options_asked() {
    let with = |limit| {
        let mut options = Dictionary::new();
        options.set("max_streams", limit);
        input_file_with(&fixture("clip.mp4"), || false, options)
    };
    assert!(with("2").is_ok_and(plays));
    assert!(with("1").is_err(), "fewer streams than it has");
}

/// What it asks whether to stop is kept as long as the input, and no
/// longer, whether it opens or not.
#[test]
fn a_file_is_read_until_told_to_stop() {
    let stopped = Arc::new(AtomicBool::new(false));
    let opened = |path: &Path| {
        let stopped = Arc::clone(&stopped);
        let stop = move || stopped.load(Ordering::SeqCst);
        input_file_with(path, stop, Dictionary::new())
    };
    let clip = fixture("clip.mp4");
    let input = opened(&clip).expect("the fixture");
    assert_eq!(Arc::strong_count(&stopped), 2);
    assert!(plays(input), "not told to");
    assert_eq!(Arc::strong_count(&stopped), 1, "closed");

    assert!(opened(&clip.with_file_name("gone.mp4")).is_err());
    assert_eq!(Arc::strong_count(&stopped), 1, "never opened");

    stopped.store(true, Ordering::SeqCst);
    let told = opened(&clip).map(|_| ()).unwrap_err();
    assert_eq!(told, Error::Exit);
    assert_eq!(Arc::strong_count(&stopped), 1, "given up on");
}

/// A reader of `bytes` that then ends, or breaks off.
struct Broken {
    bytes: std::io::Cursor<Vec<u8>>,
    breaks: bool,
}

impl std::io::Read for Broken {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self.bytes.read(buffer)? {
            0 if self.breaks => Err(std::io::Error::from_raw_os_error(ffmpeg_next::error::EIO)),
            read => Ok(read),
        }
    }
}

/// FFmpeg's demuxers end the file for both.
#[test]
fn a_read_that_broke_off_is_told_from_the_end_of_the_file() {
    let bytes = fs::read(fixture("clip-subs.mkv")).unwrap();
    for breaks in [false, true] {
        let half = Broken {
            bytes: std::io::Cursor::new(bytes[..bytes.len() / 2].to_vec()),
            breaks,
        };
        let io = StreamIo::from_read(half).unwrap();
        let mut input = format::input_from_stream(io, None, None).unwrap();
        assert_eq!(read_error(&input), None, "yet");
        let mut read = 0;
        while ffmpeg_next::Packet::empty().read(&mut input).is_ok() {
            read += 1;
        }
        assert!(read > 0);
        assert_eq!(read_error(&input).is_some(), breaks);
    }
}

/// The URL of the fixture `name` on a server that answers one request, with
/// the headers `says`, and says no length but there.
fn served_unsized(name: &str, says: &str) -> String {
    let body = fs::read(fixture(name)).unwrap();
    let head = format!("HTTP/1.1 200 OK\r\n{says}Connection: close\r\n\r\n");
    let listening = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listening.local_addr().unwrap().port();
    thread::spawn(move || {
        let (mut stream, _) = listening.accept().unwrap();
        let request = BufReader::new(stream.try_clone().unwrap()).lines();
        request
            .take_while(|line| line.as_ref().is_ok_and(|line| !line.is_empty()))
            .for_each(drop);
        // Its client may go before it's all sent.
        stream.write_all(head.as_bytes()).ok();
        stream.write_all(&body).ok();
    });
    url(port, name)
}

/// How many packets `input` has, and the error that they end with.
fn read_through(mut input: Input) -> (usize, Error, Option<Error>) {
    let mut read = 0;
    loop {
        match read_packet(&mut input) {
            Ok(_) => read += 1,
            Err(err) => return (read, err, read_error(&input)),
        }
    }
}

/// Whether or not its server says that it sends byte ranges.
#[test]
fn a_file_whose_server_says_no_length_ends_with_its_response() {
    for name in ["clip-subs.mkv", "tune.flac"] {
        let whole = read_through(input_file(&fixture(name)).unwrap());
        assert_eq!((whole.1, whole.2), (Error::Eof, None), "{name}");
        for ranges in ["", "Accept-Ranges: bytes\r\n"] {
            let url = served_unsized(name, ranges);
            let input = input_stream(&url, None, || false).unwrap();
            assert_eq!(read_through(input), whole, "{name}, {ranges:?}");
        }
    }
}

#[test]
fn a_file_can_seek_unless_its_server_sends_it_only_whole() {
    assert!(can_seek(&input_file(&fixture("clip-subs.mkv")).unwrap()));
    for (says, can) in [("", false), ("Accept-Ranges: bytes\r\n", true)] {
        let url = served_unsized("clip-subs.mkv", says);
        let input = input_stream(&url, None, || false).unwrap();
        assert_eq!(can_seek(&input), can, "{says:?}");
    }
}

/// Else it would take the start of the file for what follows.
#[test]
fn ffmpeg_connects_again_only_for_a_file_that_it_can_go_on_in() {
    let length = fs::metadata(fixture("clip-subs.mkv")).unwrap().len();
    let length = format!("Content-Length: {length}\r\n");
    let ranges = "Accept-Ranges: bytes\r\n";
    for (says, again) in [
        (format!("{length}{ranges}"), "true"),
        (length, "false"),
        (ranges.to_owned(), "false"),
        (String::new(), "false"),
    ] {
        let url = served_unsized("clip-subs.mkv", &says);
        let input = input_stream(&url, None, || false).unwrap();
        // SAFETY: the input is open, and so is its reader.
        let set = unsafe { option((*input.as_ptr()).pb, RECONNECT) };
        assert_eq!(set.as_deref(), Some(again), "{says:?}");
    }
}

/// It opens the segment it seeks to.
#[test]
fn a_playlist_can_seek_though_its_server_sends_files_only_whole() {
    let served = Served::new(|url| {
        vec![
            ("list.m3u8", playlist(&url("tune.flac")).into_bytes()),
            ("tune.flac", fs::read(fixture("tune.flac")).unwrap()),
        ]
    });
    for (name, can) in [("list.m3u8", true), ("tune.flac", false)] {
        let input = input_stream(&served.url(name), None, || false).unwrap();
        assert_eq!(can_seek(&input), can, "{name}");
    }
}
