use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::path::PathBuf;
use std::thread::JoinHandle;

use super::*;
use crate::testing::http::{self, Unsized};
use crate::testing::test_folder;

/// Longer than FFmpeg reads at once.
const LONG: usize = 100_000;

/// More than any file here holds: a file read again and again ends there.
const LIMIT: usize = 4 * LONG;

/// `count` bytes, no 256 in a row like those before them.
fn bytes(count: usize) -> Vec<u8> {
    (0..count).map(|at| (at ^ (at >> 8)) as u8).collect()
}

/// A folder of the test `name` with `body` in it, as `file`.
fn folder(name: &str, body: &[u8]) -> PathBuf {
    let dir = test_folder(&format!("fetch-{name}"));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("file"), body).unwrap();
    dir
}

/// The file at `url`, as Plays fetches one; none if it is read past
/// `LIMIT`.
fn fetched(url: &str, options: Dictionary) -> Option<Vec<u8>> {
    let fetched = fetch(url, None, options, LIMIT, &|| false).unwrap();
    fetched.map(|fetched| fetched.body)
}

#[test]
fn a_file_of_no_length_ends_where_its_server_ends_it() {
    let dir = folder("unsized", &bytes(LONG));
    for ends in [Unsized::Chunked, Unsized::Closed] {
        for ranges in [false, true] {
            let (address, asked) = http::serve_unsized(dir.clone(), ends, ranges);
            let url = format!("http://{address}/file");
            let got = fetched(&url, ffmpeg_safe::network_options());
            assert!(got == Some(bytes(LONG)), "{ends:?}, ranges {ranges}");
            let asked = asked.lock().unwrap().len();
            assert_eq!(asked, 1, "{ends:?}, ranges {ranges}: asked for once");
        }
    }
}

#[test]
fn an_empty_file_of_no_length_is_empty() {
    let dir = folder("empty", &[]);
    let (address, _) = http::serve_unsized(dir, Unsized::Closed, false);
    let url = format!("http://{address}/file");
    let got = fetched(&url, ffmpeg_safe::network_options());
    assert_eq!(got, Some(Vec::new()));
}

/// Nothing tells it from one that ended.
#[test]
fn a_file_of_no_length_broken_off_is_what_came_of_it() {
    let dir = folder("broken-off", &bytes(LONG));
    for ranges in [false, true] {
        let (address, asked) = http::serve_unsized(dir.clone(), Unsized::BrokenOff, ranges);
        let url = format!("http://{address}/file");
        let got = fetched(&url, ffmpeg_safe::network_options());
        assert!(
            got.as_deref() == Some(&bytes(LONG)[..LONG / 2]),
            "ranges {ranges}"
        );
        assert_eq!(asked.lock().unwrap().len(), 1, "ranges {ranges}");
    }
}

/// The address of a file `LONG` long, as its server says, which sends as
/// much of it for each request as `parts` say; and the ranges asked for.
fn served_in(parts: &'static [[usize; 2]]) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let body = bytes(LONG);
        let mut ranges = Vec::new();
        for &[from, to] in parts {
            let (mut stream, _) = listener.accept().unwrap();
            let request = BufReader::new(&stream).lines().map_while(Result::ok);
            let request: Vec<String> = request.take_while(|line| !line.is_empty()).collect();
            ranges.extend(request.into_iter().filter(|line| line.starts_with("Range")));
            write!(
                stream,
                "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\n\
                 Content-Range: bytes {from}-{}/{LONG}\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                LONG - 1,
                LONG - from,
            )
            .unwrap();
            stream.write_all(&body[from..to]).unwrap();
        }
        ranges
    });
    (url, server)
}

/// One whose server said how long it is is asked for again, from where it
/// broke off.
#[test]
fn a_file_of_a_length_goes_on_where_it_broke_off() {
    let (url, server) = served_in(&[[0, LONG / 2], [LONG / 2, LONG]]);
    let got = fetched(&url, ffmpeg_safe::network_options());
    assert!(got == Some(bytes(LONG)));
    let ranges = server.join().unwrap();
    assert_eq!(ranges, ["Range: bytes=0-", "Range: bytes=50000-"]);
}

#[test]
fn a_file_of_a_length_broken_off_for_good_isnt_whole() {
    let (url, server) = served_in(&[[0, LONG / 2]]);
    let got = fetch(&url, None, Dictionary::new(), LIMIT, &|| false);
    assert!(got.is_err(), "half of it isn't taken for all of it");
    server.join().unwrap();
}

/// Its start, which its server sends again, isn't taken for the rest of it.
#[test]
fn a_file_sent_only_whole_and_broken_off_isnt_whole() {
    let dir = folder("whole-broken-off", &bytes(LONG));
    let (address, asked) = http::serve_whole_breaking_off(dir, 1);
    let url = format!("http://{address}/file");
    let options = ffmpeg_safe::network_options();
    let got = fetch(&url, None, options, LIMIT, &|| false);
    assert!(
        got.is_err(),
        "it got {:?} bytes",
        got.map(|got| got.map(|it| it.body.len()))
    );
    assert_eq!(asked.lock().unwrap().len(), 1);
}

/// The key and the IV `encrypted` is encrypted with, as FFmpeg's options.
pub const KEY: [(&str, &str); 2] = [
    ("key", "2b7e151628aed2a6abf7158809cf4f3c"),
    ("iv", "000102030405060708090a0b0c0d0e0f"),
];

/// A file encrypted, and what it holds: CBC-AES128 of NIST SP 800-38A,
/// F.2.1. Its last byte, 0x10, says that its last block is padding.
pub fn encrypted() -> (Vec<u8>, Vec<u8>) {
    let encrypted = hex(
        "7649abac8119b246cee98e9b12e9197d5086cb9b507219ee95db113a917678b2\
         73bed6b8e3c1743b7116e69e222295163ff1caa1681fac09120eca307586e1a7",
    );
    let plain = hex(
        "6bc1bee22e409f96e93d7e117393172aae2d8a571e03ac9c9eb76fac45af8e51\
         30c81c46a35ce411e5fbc1191a0a52ef",
    );
    (encrypted, plain)
}

#[test]
fn an_encrypted_file_of_no_length_ends_where_its_server_ends_it() {
    let (encrypted, plain) = encrypted();
    let dir = folder("encrypted", &encrypted);
    for ends in [Unsized::Chunked, Unsized::Closed] {
        let (address, asked) = http::serve_unsized(dir.clone(), ends, false);
        let mut options = ffmpeg_safe::network_options();
        for (name, value) in KEY {
            options.set(name, value);
        }
        let got = fetched(&format!("crypto+http://{address}/file"), options);
        assert_eq!(got.as_ref(), Some(&plain), "{ends:?}");
        assert_eq!(asked.lock().unwrap().len(), 1, "{ends:?}: asked for once");
    }
}

/// The bytes `text` says in hexadecimal.
fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
        .collect()
}
