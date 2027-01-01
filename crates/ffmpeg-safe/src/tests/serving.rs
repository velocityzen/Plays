use std::fs;
use std::io::{self, BufRead, BufReader, Cursor, Read as _, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;

use ffmpeg_next::Error;
use ffmpeg_next::format::context::Input;
use ffmpeg_next::util::error::ECONNRESET;

use super::{NotOpened, Serve, Served, ServedInput, input_stream_serving};
use crate::{input_file, network_options};

/// A fixture of the workspace's.
fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures")
        .join(name)
}

/// Where nothing answers: what is asked of it is served, or fails.
const NOWHERE: &str = "http://127.0.0.1:9";

/// An HLS playlist of `segments`, each `(address, byte range)`, in order.
fn playlist(segments: &[(&str, Option<(usize, usize)>)]) -> String {
    let mut list = String::from("#EXTM3U\n#EXT-X-VERSION:4\n#EXT-X-TARGETDURATION:10\n");
    for (segment, range) in segments {
        list.push_str("#EXTINF:10,\n");
        if let Some((length, offset)) = range {
            list.push_str(&format!("#EXT-X-BYTERANGE:{length}@{offset}\n"));
        }
        list.push_str(segment);
        list.push('\n');
    }
    list + "#EXT-X-ENDLIST\n"
}

/// How many packets `input` has, read to its end.
fn packets(mut input: Input) -> usize {
    input.packets().count()
}

/// The packets of `tune.flac`, opened as a file.
fn tune_packets() -> usize {
    packets(input_file(&fixture("tune.flac")).unwrap())
}

/// What serves in these tests: the playlist `list` for its address, and for
/// any other the bytes `body`, if it has some, from byte `at` of them.
#[derive(Default)]
struct Bodies {
    list: String,
    body: Option<Vec<u8>>,
    at: u64,
    /// What it was asked for: each address, with its options.
    asked: Vec<(String, Vec<(String, String)>)>,
    /// How many of its readers were dropped.
    dropped: Arc<AtomicUsize>,
    /// Says to stop, once it was asked for so many addresses.
    stops: Option<(usize, Arc<AtomicBool>)>,
    /// How many bytes its readers gave.
    read: usize,
}

impl Bodies {
    /// One that serves a playlist of `segments`, and `body` for each.
    fn new(segments: &[(&str, Option<(usize, usize)>)], body: Option<Vec<u8>>) -> Self {
        Self {
            list: playlist(segments),
            body,
            ..Self::default()
        }
    }

    /// The addresses it was asked for.
    fn urls(&self) -> Vec<&str> {
        self.asked.iter().map(|(url, _)| url.as_str()).collect()
    }
}

/// A reader of `Bodies`.
struct Body {
    bytes: Cursor<Vec<u8>>,
    dropped: Arc<AtomicUsize>,
}

impl Drop for Body {
    fn drop(&mut self) {
        self.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

impl Serve for Bodies {
    type Reader = Body;

    fn serve(&mut self, url: &str, options: &[(String, String)]) -> Option<Served<Body>> {
        self.asked.push((url.to_owned(), options.to_vec()));
        if let Some((asked, stop)) = &self.stops
            && self.asked.len() == *asked
        {
            stop.store(true, Ordering::SeqCst);
        }
        let (bytes, at) = if url.ends_with(".m3u8") {
            (self.list.clone().into_bytes(), 0)
        } else {
            (self.body.clone()?, self.at)
        };
        let reader = Body {
            bytes: Cursor::new(bytes),
            dropped: Arc::clone(&self.dropped),
        };
        Some(Served { reader, at })
    }

    fn read(&mut self, reader: &mut Body, buffer: &mut [u8]) -> io::Result<usize> {
        let read = reader.bytes.read(buffer)?;
        self.read += read;
        Ok(read)
    }
}

/// The stream that `server` serves, its playlist at `NOWHERE`.
fn open(server: Bodies) -> ServedInput<Bodies> {
    let url = format!("{NOWHERE}/list.m3u8");
    input_stream_serving(&url, || false, network_options(), server)
        .map_err(|failed| failed.error)
        .expect("the stream")
}

/// How many packets `input` has, read to its end.
fn read_out(input: &mut ServedInput<Bodies>) -> usize {
    std::iter::from_fn(|| input.read_packet().ok()).count()
}

/// The bytes of `tune.flac`.
fn tune() -> Vec<u8> {
    fs::read(fixture("tune.flac")).unwrap()
}

#[test]
fn what_it_serves_is_read_in_place_of_what_ffmpeg_opens() {
    let segment = format!("{NOWHERE}/a.flac");
    let mut input = open(Bodies::new(&[(&segment, None)], Some(tune())));
    assert_eq!(read_out(&mut input), tune_packets());
    let list = format!("{NOWHERE}/list.m3u8");
    assert_eq!(input.server().urls(), [list.as_str(), segment.as_str()]);
}

/// What serves an input is there between two of its reads, and serves the
/// next read as it was changed.
#[test]
fn what_serves_an_input_can_be_looked_at_and_changed_between_its_reads() {
    let segments = ["a", "b"].map(|name| format!("{NOWHERE}/{name}.flac"));
    let listed = [(segments[0].as_str(), None), (segments[1].as_str(), None)];
    let mut input = open(Bodies::new(&listed, Some(tune())));
    input.read_packet().unwrap();
    let read = input.server().read;
    assert!(read > 0);
    assert!(input.server().urls().len() < 3, "its last is still to come");
    input.server_mut().body = Some(Vec::new());
    assert!(read_out(&mut input) < tune_packets(), "only the first");
    assert_eq!(input.server().urls().len(), 3);
    assert_eq!(
        input.server().read,
        tune().len() + input.server().list.len()
    );
}

/// Alone, the input keeps what serves it, and frees it once it's closed.
#[test]
fn an_input_alone_is_served_on_and_frees_what_serves_it() {
    let dropped = Arc::new(AtomicUsize::new(0));
    let server = Bodies {
        dropped: Arc::clone(&dropped),
        ..Bodies::new(&[(&format!("{NOWHERE}/a.flac"), None)], Some(tune()))
    };
    let input = open(server).into_input();
    assert!(Arc::strong_count(&dropped) > 1);
    // Read on another thread than it was opened on.
    let read = thread::spawn(move || packets(input)).join().unwrap();
    assert_eq!(read, tune_packets());
    assert_eq!(Arc::strong_count(&dropped), 1, "freed");
    assert_eq!(dropped.load(Ordering::SeqCst), 2, "each reader once");
}

/// A web server on this computer, serving `files` by name, each answered
/// on a connection of its own; how many requests it answered.
fn serve(files: Vec<(&'static str, Vec<u8>)>) -> (u16, Arc<AtomicUsize>) {
    let listening = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listening.local_addr().unwrap().port();
    let answered = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&answered);
    thread::spawn(move || {
        for stream in listening.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut request = BufReader::new(&stream).lines();
            let Some(Ok(asked)) = request.next() else {
                continue;
            };
            for line in request.by_ref() {
                if line.map_or(true, |line| line.is_empty()) {
                    break;
                }
            }
            let path = asked.split(' ').nth(1).unwrap_or_default().to_owned();
            let body = files
                .iter()
                .find(|(name, _)| path == format!("/{name}"))
                .map(|(_, body)| body.as_slice())
                .unwrap_or_default();
            let mut answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .into_bytes();
            answer.extend_from_slice(body);
            counted.fetch_add(1, Ordering::SeqCst);
            stream.write_all(&answer).ok();
        }
    });
    (port, answered)
}

#[test]
fn what_it_leaves_ffmpeg_opens() {
    let (port, answered) = serve(vec![("tune.flac", tune())]);
    let segment = format!("http://127.0.0.1:{port}/tune.flac");
    let mut input = open(Bodies::new(&[(&segment, None)], None));
    assert_eq!(read_out(&mut input), tune_packets());
    assert_eq!(
        answered.load(Ordering::SeqCst),
        1,
        "FFmpeg fetched the tune"
    );
    assert_eq!(input.server().urls()[1], segment);
}

#[test]
fn it_is_told_the_options_ffmpeg_opens_with() {
    let length = tune().len();
    let segment = format!("{NOWHERE}/a.flac");
    let mut input = open(Bodies::new(&[(&segment, Some((length, 0)))], Some(tune())));
    assert_eq!(read_out(&mut input), tune_packets());
    let options = &input.server().asked[1].1;
    let option = |name: &str| {
        options
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
    };
    assert_eq!(option("offset").as_deref(), Some("0"));
    assert_eq!(option("end_offset"), Some(length.to_string()));
}

/// The packets of `tune.flac`, served at byte 1000 of a file a playlist on
/// disk names, as starting at byte `at` of it.
fn tune_from_a_byte_of_a_file(at: u64) -> Result<usize, Error> {
    let segment = ("file:/nowhere/a.flac", Some((tune().len(), 1000)));
    let server = Bodies {
        at,
        ..Bodies::new(&[segment], Some(tune()))
    };
    let mut options = ffmpeg_next::Dictionary::new();
    options.set("protocol_whitelist", crate::FILE_PROTOCOLS);
    input_stream_serving("file:/nowhere/list.m3u8", || false, options, server)
        .map(|mut input| read_out(&mut input))
        .map_err(|failed| failed.error)
}

#[test]
fn a_reader_from_a_byte_of_a_file_is_read_from_there_as_ffmpeg_seeks_to_it() {
    assert_eq!(tune_from_a_byte_of_a_file(1000), Ok(tune_packets()));
    // Said to start at the file's start, FFmpeg skips to byte 1000 of it.
    assert_ne!(tune_from_a_byte_of_a_file(0), Ok(tune_packets()));
}

#[test]
fn each_reader_is_dropped_once_its_read_is_closed() {
    let segments = ["a", "b"].map(|name| format!("{NOWHERE}/{name}.flac"));
    let listed = [(segments[0].as_str(), None), (segments[1].as_str(), None)];
    let mut input = open(Bodies::new(&listed, Some(tune())));
    // Two FLAC files one after the other read as one, the second's header
    // in the middle: more than one alone has.
    assert!(read_out(&mut input) > tune_packets());
    let server = input.server();
    assert_eq!(server.asked.len(), 3, "the playlist and two segments");
    let dropped = Arc::clone(&server.dropped);
    drop(input);
    assert_eq!(dropped.load(Ordering::SeqCst), 3);
}

/// What serves readers that each fail as `fails` says.
struct Failing(fn() -> io::Error);

impl Serve for Failing {
    type Reader = ();

    fn serve(&mut self, _: &str, _: &[(String, String)]) -> Option<Served<()>> {
        Some(().into())
    }

    fn read(&mut self, (): &mut (), _: &mut [u8]) -> io::Result<usize> {
        Err((self.0)())
    }
}

/// The error that an open of what `server` serves fails with, if it does.
fn error_of<S: Serve>(server: S) -> Option<Error> {
    let url = format!("{NOWHERE}/a.flac");
    let opened = input_stream_serving(&url, || false, network_options(), server);
    opened.err().map(|failed| failed.error)
}

#[test]
fn a_reader_that_fails_fails_the_open_with_its_error() {
    let reset = Failing(|| io::Error::from_raw_os_error(ECONNRESET));
    assert_eq!(error_of(reset), Some(Error::Other { errno: ECONNRESET }));
}

/// The address of a playlist, or one that has a zero in it, which none has.
fn addresses() -> [String; 2] {
    [format!("{NOWHERE}/list.m3u8"), format!("{NOWHERE}/\0.m3u8")]
}

#[test]
fn what_was_to_serve_an_input_that_does_not_open_comes_back() {
    let [list, zero] = addresses();
    let segment = format!("{NOWHERE}/a.ts");
    let bodies = || Bodies::new(&[(&segment, None)], Some(b"no media".to_vec()));
    let open = |url: &str, stop: bool| {
        input_stream_serving(url, move || stop, network_options(), bodies())
            .err()
            .expect("nothing to play")
    };
    let NotOpened { error, server } = open(&list, true);
    assert_eq!(error, Error::Exit, "told to stop first");
    assert!(server.asked.is_empty(), "it serves nothing");
    let NotOpened { server, .. } = open(&zero, false);
    assert!(server.asked.is_empty(), "no address");
    let NotOpened { server, .. } = open(&list, false);
    assert!(server.asked.len() > 1, "what it noted: {:?}", server.asked);
    let dropped = server.dropped.load(Ordering::SeqCst);
    assert_eq!(dropped, server.asked.len(), "each reader is closed");
}

#[test]
fn told_to_stop_as_it_opens_it_serves_no_more() {
    let segment = format!("{NOWHERE}/a.flac");
    let stop = Arc::new(AtomicBool::new(false));
    let server = Bodies {
        stops: Some((1, Arc::clone(&stop))),
        ..Bodies::new(&[(&segment, None)], Some(tune()))
    };
    let stops = move || stop.load(Ordering::SeqCst);
    let [list, _] = addresses();
    let opened = input_stream_serving(&list, stops, network_options(), server);
    let NotOpened { server, .. } = opened.err().expect("stopped");
    assert_eq!(server.urls(), [list.as_str()], "not its segment");
}

#[test]
fn told_to_stop_as_it_reads_it_serves_no_more() {
    let segments = ["a", "b"].map(|name| format!("{NOWHERE}/{name}.flac"));
    let listed = [(segments[0].as_str(), None), (segments[1].as_str(), None)];
    let stop = Arc::new(AtomicBool::new(false));
    let stops = Arc::clone(&stop);
    let [list, _] = addresses();
    let mut input = input_stream_serving(
        &list,
        move || stops.load(Ordering::SeqCst),
        network_options(),
        Bodies::new(&listed, Some(tune())),
    )
    .map_err(|failed| failed.error)
    .expect("the stream");
    stop.store(true, Ordering::SeqCst);
    // FFmpeg's HLS reads what it has, and ends at the next segment.
    read_out(&mut input);
    let urls = input.server().urls();
    assert!(!urls.contains(&segments[1].as_str()), "{urls:?}");
}

/// What panics as it serves, or as it reads what it served.
struct Panics {
    serving: bool,
}

impl Serve for Panics {
    type Reader = ();

    fn serve(&mut self, _: &str, _: &[(String, String)]) -> Option<Served<()>> {
        assert!(!self.serving, "serving");
        Some(().into())
    }

    fn read(&mut self, (): &mut (), _: &mut [u8]) -> io::Result<usize> {
        panic!("reading")
    }
}

#[test]
fn a_panic_serving_or_reading_fails_the_open() {
    for serving in [true, false] {
        assert!(error_of(Panics { serving }).is_some(), "serving: {serving}");
    }
}
