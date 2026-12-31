use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::thread::{self, JoinHandle};

use super::*;
use crate::network_options;

/// The bytes that the server of these tests has.
fn body() -> Vec<u8> {
    (0..=255).cycle().take(100_000).collect()
}

/// The URL of `body`, on a server that answers one request, for the bytes
/// `from` up to `to`; and the range that was asked for.
fn served(from: usize, to: usize) -> (String, JoinHandle<Option<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let lines = BufReader::new(&stream).lines().map_while(Result::ok);
        let range = lines
            .take_while(|line| !line.is_empty())
            .filter_map(|line| line.strip_prefix("Range: ").map(str::to_owned))
            .last();
        let body = body();
        write!(
            stream,
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {from}-{}/{}\r\n\
             Content-Length: {}\r\nConnection: close\r\n\r\n",
            to - 1,
            body.len(),
            to - from,
        )
        .unwrap();
        stream.write_all(&body[from..to]).unwrap();
        range
    });
    (url, server)
}

/// A part of a file is asked for alone, and the size is still that of all of
/// it.
#[test]
fn a_part_of_a_file_is_read_alone() {
    let (from, to) = (1_000, 90_000);
    let (url, server) = served(from, to);
    let mut options = network_options();
    options.set("offset", &from.to_string());
    options.set("end_offset", &to.to_string());
    let mut connection = Connection::open(url.as_bytes(), None, options, || false).unwrap();
    assert_eq!(connection.size(), Some(body().len() as u64));
    let read = connection.read_all(body().len()).unwrap().unwrap();
    assert!(read == body()[from..to], "{} bytes", read.len());
    assert_eq!(server.join().unwrap().as_deref(), Some("bytes=1000-89999"));
}

#[test]
fn a_file_longer_than_the_limit_isnt_read() {
    let (url, server) = served(0, 100_000);
    let mut connection =
        Connection::open(url.as_bytes(), None, network_options(), || false).unwrap();
    assert_eq!(connection.read_all(50_000), Ok(None));
    drop(connection);
    let _ = server.join();
}

/// Told to stop, or with no server there, it does not open.
#[test]
fn a_connection_that_stops_or_finds_no_server_fails() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/file", listener.local_addr().unwrap());
    let open = |stop| Connection::open(url.as_bytes(), None, network_options(), move || stop);
    assert!(open(true).is_err());
    drop(listener);
    assert!(open(false).is_err());
}
