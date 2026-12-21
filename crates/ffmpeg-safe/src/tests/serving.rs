use std::fs;
use std::io::{self, BufRead, BufReader, Cursor, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use ffmpeg_next::Error;
use ffmpeg_next::format::context::Input;
use ffmpeg_next::util::error::ECONNRESET;

use super::{Reader, Served, input_stream_serving};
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

/// What was asked of a serve function: each address, with its options.
type Asked = Arc<Mutex<Vec<(String, Vec<(String, String)>)>>>;

#[test]
fn what_it_serves_is_read_in_place_of_what_ffmpeg_opens() {
    let tune = fs::read(fixture("tune.flac")).unwrap();
    let list = playlist(&[(&format!("{NOWHERE}/a.flac"), None)]);
    let asked = Asked::default();
    let noted = Arc::clone(&asked);
    let input = input_stream_serving(
        &format!("{NOWHERE}/list.m3u8"),
        || false,
        network_options(),
        Box::new(move |url, options| {
            noted
                .lock()
                .unwrap()
                .push((url.to_owned(), options.to_vec()));
            let body = if url.ends_with("list.m3u8") {
                list.clone().into_bytes()
            } else {
                tune.clone()
            };
            Some(Served::from(Box::new(Cursor::new(body)) as Reader))
        }),
    )
    .expect("the stream");

    assert_eq!(packets(input), tune_packets());
    let urls: Vec<String> = asked.lock().unwrap().iter().map(|a| a.0.clone()).collect();
    assert_eq!(
        urls,
        [format!("{NOWHERE}/list.m3u8"), format!("{NOWHERE}/a.flac")]
    );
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
    let (port, answered) = serve(vec![("tune.flac", fs::read(fixture("tune.flac")).unwrap())]);
    let at = format!("http://127.0.0.1:{port}");
    let list = playlist(&[(&format!("{at}/tune.flac"), None)]);
    let asked = Asked::default();
    let noted = Arc::clone(&asked);
    let input = input_stream_serving(
        &format!("{NOWHERE}/list.m3u8"),
        || false,
        network_options(),
        Box::new(move |url, options| {
            noted
                .lock()
                .unwrap()
                .push((url.to_owned(), options.to_vec()));
            url.ends_with("list.m3u8")
                .then(|| Served::from(Box::new(Cursor::new(list.clone().into_bytes())) as Reader))
        }),
    )
    .expect("the stream");

    assert_eq!(packets(input), tune_packets());
    assert_eq!(
        answered.load(Ordering::SeqCst),
        1,
        "FFmpeg fetched the tune"
    );
    let urls: Vec<String> = asked.lock().unwrap().iter().map(|a| a.0.clone()).collect();
    assert_eq!(urls[1], format!("{at}/tune.flac"));
}

#[test]
fn it_is_told_the_options_ffmpeg_opens_with() {
    let tune = fs::read(fixture("tune.flac")).unwrap();
    let length = tune.len();
    let list = playlist(&[(&format!("{NOWHERE}/a.flac"), Some((length, 0)))]);
    let asked = Asked::default();
    let noted = Arc::clone(&asked);
    let input = input_stream_serving(
        &format!("{NOWHERE}/list.m3u8"),
        || false,
        network_options(),
        Box::new(move |url, options| {
            noted
                .lock()
                .unwrap()
                .push((url.to_owned(), options.to_vec()));
            let body = if url.ends_with("list.m3u8") {
                list.clone().into_bytes()
            } else {
                tune.clone()
            };
            Some(Served::from(Box::new(Cursor::new(body)) as Reader))
        }),
    )
    .expect("the stream");

    assert_eq!(packets(input), tune_packets());
    let asked = asked.lock().unwrap();
    let options = &asked[1].1;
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
    let tune = fs::read(fixture("tune.flac")).unwrap();
    let list = playlist(&[("file:/nowhere/a.flac", Some((tune.len(), 1000)))]);
    let mut options = ffmpeg_next::Dictionary::new();
    options.set("protocol_whitelist", crate::FILE_PROTOCOLS);
    let input = input_stream_serving(
        "file:/nowhere/list.m3u8",
        || false,
        options,
        Box::new(move |url, _| {
            Some(if url.ends_with("list.m3u8") {
                Served::from(Box::new(Cursor::new(list.clone().into_bytes())) as Reader)
            } else {
                Served {
                    reader: Box::new(Cursor::new(tune.clone())),
                    at,
                }
            })
        }),
    )?;
    Ok(packets(input))
}

#[test]
fn a_reader_from_a_byte_of_a_file_is_read_from_there_as_ffmpeg_seeks_to_it() {
    assert_eq!(tune_from_a_byte_of_a_file(1000), Ok(tune_packets()));
    // Said to start at the file's start, FFmpeg skips to byte 1000 of it.
    assert_ne!(tune_from_a_byte_of_a_file(0), Ok(tune_packets()));
}

/// A reader of `body` that counts itself dropped in `dropped`.
struct Counted {
    body: Cursor<Vec<u8>>,
    dropped: Arc<AtomicUsize>,
}

impl Read for Counted {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.body.read(buffer)
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn each_reader_is_dropped_once_its_read_is_closed() {
    let tune = fs::read(fixture("tune.flac")).unwrap();
    let list = playlist(&[
        (&format!("{NOWHERE}/a.flac"), None),
        (&format!("{NOWHERE}/b.flac"), None),
    ]);
    let (served, dropped) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (counted, counting) = (Arc::clone(&served), Arc::clone(&dropped));
    let input = input_stream_serving(
        &format!("{NOWHERE}/list.m3u8"),
        || false,
        network_options(),
        Box::new(move |url, _| {
            counted.fetch_add(1, Ordering::SeqCst);
            let body = if url.ends_with("list.m3u8") {
                list.clone().into_bytes()
            } else {
                tune.clone()
            };
            Some(Served::from(Box::new(Counted {
                body: Cursor::new(body),
                dropped: Arc::clone(&counting),
            }) as Reader))
        }),
    )
    .expect("the stream");

    // Two FLAC files one after the other read as one, the second's header
    // in the middle: more than one alone has.
    assert!(packets(input) > tune_packets());
    assert_eq!(
        served.load(Ordering::SeqCst),
        3,
        "the playlist and two segments"
    );
    assert_eq!(dropped.load(Ordering::SeqCst), 3);
}

/// A reader that fails as a connection reset by its server does.
struct Reset;

impl Read for Reset {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::from_raw_os_error(ECONNRESET))
    }
}

#[test]
fn a_reader_that_fails_fails_the_open_with_its_error() {
    let opened = input_stream_serving(
        &format!("{NOWHERE}/a.flac"),
        || false,
        network_options(),
        Box::new(|_, _| Some(Served::from(Box::new(Reset) as Reader))),
    );
    assert_eq!(opened.err(), Some(Error::Other { errno: ECONNRESET }));
}

#[test]
fn told_to_stop_first_it_serves_nothing() {
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    let opened = input_stream_serving(
        &format!("{NOWHERE}/list.m3u8"),
        || true,
        network_options(),
        Box::new(move |_, _| {
            counted.fetch_add(1, Ordering::SeqCst);
            None
        }),
    );
    assert_eq!(opened.err(), Some(Error::Exit));
    assert_eq!(asked.load(Ordering::SeqCst), 0);
}

#[test]
fn told_to_stop_as_it_reads_it_serves_no_more() {
    let tune = fs::read(fixture("tune.flac")).unwrap();
    let list = playlist(&[
        (&format!("{NOWHERE}/a.flac"), None),
        (&format!("{NOWHERE}/b.flac"), None),
    ]);
    let stop = Arc::new(AtomicBool::new(false));
    let (stops, stopping) = (Arc::clone(&stop), Arc::clone(&stop));
    let served = Asked::default();
    let noted = Arc::clone(&served);
    let mut input = input_stream_serving(
        &format!("{NOWHERE}/list.m3u8"),
        move || stops.load(Ordering::SeqCst),
        network_options(),
        Box::new(move |url, options| {
            noted
                .lock()
                .unwrap()
                .push((url.to_owned(), options.to_vec()));
            let body = if url.ends_with("list.m3u8") {
                list.clone().into_bytes()
            } else {
                tune.clone()
            };
            Some(Served::from(Box::new(Cursor::new(body)) as Reader))
        }),
    )
    .expect("the stream");
    stopping.store(true, Ordering::SeqCst);
    // FFmpeg's HLS reads what it has, and ends at the next segment.
    let mut packet = ffmpeg_next::Packet::empty();
    let read = std::iter::repeat_with(|| packet.read(&mut input)).find(Result::is_err);
    assert!(read.is_some());
    let served = served.lock().unwrap();
    assert!(
        !served.iter().any(|(url, _)| url.ends_with("b.flac")),
        "{served:?}"
    );
}

#[test]
fn a_panic_serving_fails_the_open() {
    let opened = input_stream_serving(
        &format!("{NOWHERE}/a.flac"),
        || false,
        network_options(),
        Box::new(|_, _| panic!("serving")),
    );
    assert!(opened.is_err());
}
