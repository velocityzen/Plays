use std::net::Shutdown;
use std::time::Instant;

use network::listening::{Connections, Listening};

use super::*;

#[test]
fn reads_byte_ranges() {
    assert_eq!(range(None, 100), Ok(None));
    assert_eq!(range(Some("bytes=0-"), 100), Ok(Some((0, 99))));
    assert_eq!(range(Some("bytes=10-19"), 100), Ok(Some((10, 19))));
    assert_eq!(range(Some("bytes=90-200"), 100), Ok(Some((90, 99))));
    assert_eq!(range(Some("bytes=-10"), 100), Ok(Some((90, 99))));
    assert_eq!(range(Some("bytes=-500"), 100), Ok(Some((0, 99))));
    assert_eq!(range(Some("bytes=0-1,5-6"), 100), Ok(None));
    assert_eq!(range(Some("items=0-1"), 100), Ok(None));
    let most = "18446744073709551616";
    assert_eq!(
        range(Some(&format!("bytes=-{most}")), 100),
        Ok(Some((0, 99)))
    );
    assert_eq!(
        range(Some(&format!("bytes=90-{most}")), 100),
        Ok(Some((90, 99)))
    );
}

/// One that can't be had, all of it past the end, is refused.
#[test]
fn a_byte_range_past_the_end_is_refused() {
    assert_eq!(range(Some("bytes=100-"), 100), Err(()));
    assert_eq!(range(Some("bytes=100-200"), 100), Err(()));
    assert_eq!(range(Some("bytes=18446744073709551616-"), 100), Err(()));
    assert_eq!(range(Some("bytes=-0"), 100), Err(()));
    assert_eq!(range(Some("bytes=0-"), 0), Err(()));
    assert_eq!(range(Some("bytes=-5"), 0), Err(()));
}

/// One that isn't a byte range, ill-formed or ending before it starts,
/// is ignored, as RFC 9110 has it: all of it is sent.
#[test]
fn a_byte_range_that_isnt_one_is_ignored() {
    for spec in [
        "bytes=20-10",
        "bytes=x-",
        "bytes=5-x",
        "bytes=-x",
        "bytes=-",
        "bytes=",
        "bytes=5",
        "bytes=+1-2",
        "bytes=1-+2",
        "bytes=200-100",
    ] {
        assert_eq!(range(Some(spec), 100), Ok(None), "{spec}");
    }
}

/// What a server answers `request` with: its status, head and body.
fn asked(address: std::net::SocketAddr, request: &str) -> (u16, String, Vec<u8>) {
    let mut stream = TcpStream::connect(address).unwrap();
    stream.write_all(request.as_bytes()).unwrap();
    let mut all = Vec::new();
    stream.read_to_end(&mut all).unwrap();
    let split = all.windows(4).position(|four| four == b"\r\n\r\n").unwrap();
    let head = String::from_utf8(all[..split].to_vec()).unwrap();
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, head, all[split + 4..].to_vec())
}

/// Bytes asked for with a range that isn't one come whole, 200; with
/// one past their end, not at all, 416; and an answer of no content says
/// nothing of a length.
#[test]
fn a_range_that_isnt_one_gets_it_all_and_no_content_has_no_length() {
    let bytes: Vec<u8> = (0..100).collect();
    let server = serving(Arc::new(move |request: &Request| {
        if request.method == Method::Options {
            return Response::status(204);
        }
        Response::bytes("video/mp4", bytes.clone())
    }));
    let address = server.address();
    let get = |range: &str| {
        let request = format!("GET / HTTP/1.1\r\nRange: {range}\r\nConnection: close\r\n\r\n");
        asked(address, &request)
    };
    let (status, head, body) = get("bytes=20-10");
    assert_eq!(status, 200, "{head}");
    assert!(
        head.lines().any(|line| line == "Content-Length: 100"),
        "{head}"
    );
    assert_eq!(body, (0..100).collect::<Vec<u8>>());
    let (status, _, body) = get("bytes=10-19");
    assert_eq!((status, body), (206, (10..20).collect()));
    let (status, head, body) = get("bytes=100-");
    assert_eq!(status, 416, "{head}");
    assert!(
        head.lines()
            .any(|line| line == "Content-Range: bytes */100"),
        "{head}"
    );
    assert!(body.is_empty());

    let (status, head, body) = asked(address, "OPTIONS / HTTP/1.1\r\nConnection: close\r\n\r\n");
    assert_eq!(status, 204, "{head}");
    let length = |line: &str| line.to_ascii_lowercase().starts_with("content-length:");
    assert!(!head.lines().any(length), "{head}");
    assert!(body.is_empty());
}

/// A reader counting what's read from it.
struct Counted<R> {
    inner: R,
    read: usize,
}

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.read += n;
        Ok(n)
    }
}

/// What reading a request from `head` and then `filler` gives, and how
/// much was read.
pub(super) fn read_from(head: &str, filler: impl Read) -> (io::Result<bool>, usize) {
    let mut reader = BufReader::new(Counted {
        inner: head.as_bytes().chain(filler),
        read: 0,
    });
    let request = read_request(&mut reader).map(|request| request.is_some());
    (request, reader.get_ref().read)
}

#[test]
fn a_head_too_long_is_refused_before_it_is_all_read() {
    let endless = || io::repeat(b'a').take(8 << 20);
    for (head, filler) in [
        ("", Box::new(endless()) as Box<dyn Read>),
        ("GET / HTTP/1.1\r\nX-Long: ", Box::new(endless())),
        ("", Box::new(io::Cursor::new(b"\r\n".repeat(1 << 20)))),
    ] {
        let (request, read) = read_from(head, filler);
        assert_eq!(
            request.map_err(|err| err.kind()).err(),
            Some(io::ErrorKind::InvalidData),
            "after {head:?}"
        );
        assert!(read < 2 * MAX_HEAD, "{read} bytes read after {head:?}");
    }
    let (request, _) = read_from(
        "\r\nGET /a?b HTTP/1.1\r\nRange: bytes=0-\r\n\r\n",
        io::empty(),
    );
    assert!(request.unwrap(), "a head as long as it may be is read");
}

/// A server on this computer answering every request with 200, timed by
/// `clock`.
fn server(clock: Clock) -> Listening {
    serving_by(Arc::new(|_: &Request| Response::status(200)), clock)
}

/// A server on this computer answering every request as `handler` does.
fn serving(handler: Handler) -> Listening {
    serving_by(handler, Clock::system())
}

/// As `serving`, its requests timed by `clock`.
fn serving_by(handler: Handler, clock: Clock) -> Listening {
    serving_with(handler, clock, None)
}

/// As `serving_by`, over TLS with `certificate` too, where there's one.
fn serving_with(handler: Handler, clock: Clock, certificate: Option<Certificate>) -> Listening {
    let timed = (Connections::new(LIMITS), clock.clone());
    let at = (std::net::Ipv4Addr::LOCALHOST, 0).into();
    let serve = move |taken| serve(&taken, &clock, &handler, certificate.as_ref());
    Listening::start(at, "stream-server", timed, |_| true, serve).unwrap()
}

/// This computer's address the servers here listen at.
const HERE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

/// Whether a request on `stream` is answered, rather than the
/// connection closed.
fn answered(mut stream: TcpStream) -> bool {
    let asked = stream.write_all(b"GET / HTTP/1.1\r\nConnection: close\r\n\r\n");
    let mut response = Vec::new();
    let _ = stream.read_to_end(&mut response);
    asked.is_ok() && response.starts_with(b"HTTP/1.1 200")
}

/// One device's connections past the most it may have at once are closed;
/// once one of its own closes, it's served again.
#[test]
fn connections_past_the_most_served_at_once_are_closed() {
    let server = server(Clock::system());
    let (address, connections) = (server.address(), server.connections());
    let open: Vec<_> = (0..LIMITS.from_one)
        .map(|_| TcpStream::connect(address).unwrap())
        .collect();
    assert!(
        !answered(TcpStream::connect(address).unwrap()),
        "one too many is closed"
    );
    assert_eq!(connections.open().len(), LIMITS.from_one);
    // Their threads see them closed, and give their places back.
    drop(open);
    connections.wait_for(0);
    assert!(answered(TcpStream::connect(address).unwrap()));
}

/// A connection to `address`, once the server has taken it and started
/// the time its first request has.
fn taken(address: std::net::SocketAddr, connections: &Connections, open: usize) -> TcpStream {
    let stream = TcpStream::connect(address).unwrap();
    connections.wait_for(open);
    stream
}

/// Send `bytes` a byte at a time, the clock stepped `every` after each.
fn trickle(stream: &mut TcpStream, bytes: &[u8], clock: &Clock, every: Duration) {
    for byte in bytes {
        stream.write_all(&[*byte]).unwrap();
        clock.step(every);
    }
}

/// Whether the server closed `stream`: none of it read, the read
/// waiting as long as it takes.
fn closed(stream: &mut TcpStream) -> bool {
    match stream.read(&mut [0; 64]) {
        Ok(n) => n == 0,
        Err(err) => err.kind() == io::ErrorKind::ConnectionReset,
    }
}

/// A head sent a byte at a time takes no longer than a whole one may:
/// one done within the time is answered, and one still coming once it's
/// past is closed, each byte coming well within it.
#[test]
fn a_head_sent_a_byte_at_a_time_takes_no_longer_than_a_whole_one_may() {
    let clock = Clock::stepped(Instant::now());
    let server = server(clock.clone());
    let (address, connections) = (server.address(), server.connections());
    let head = b"GET / HTTP/1.1\r\nConnection: close\r\nX-Slow: ";

    let mut done = taken(address, connections, 1);
    trickle(&mut done, head, &clock, IDLE / 100);
    clock.step(IDLE / 2);
    done.write_all(b"aaa\r\n\r\n").unwrap();
    let mut answer = Vec::new();
    done.read_to_end(&mut answer).unwrap();
    assert!(answer.starts_with(b"HTTP/1.1 200"), "answered within it");
    connections.wait_for(0);

    let mut slow = taken(address, connections, 1);
    trickle(&mut slow, head, &clock, IDLE / 100);
    clock.step(IDLE - IDLE / 100 * head.len() as u32);
    // Woken by the next, past its time, and told no more comes: one that
    // still took it would answer what it has, at once. Neither is sent
    // where it's closed by then, by the last of the head.
    slow.write_all(b"a").ok();
    slow.shutdown(Shutdown::Write).ok();
    assert!(closed(&mut slow), "closed once its time is over");
}

/// A connection closed as its peer is no longer served stops what it was
/// sending, and gives its place back.
#[test]
fn a_connection_closed_sends_no_more() {
    const LONG: usize = 64 << 20;
    let body = Arc::new(vec![0; LONG]);
    let server = serving(Arc::new(move |_: &Request| {
        Response::bytes("video/mp4", Arc::clone(&body))
    }));
    let (address, connections) = (server.address(), server.connections());
    let mut fetching = TcpStream::connect(address).unwrap();
    fetching.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
    // Its answer has started; the rest waits on this end, reading none.
    let mut status = [0; 12];
    fetching.read_exact(&mut status).unwrap();
    assert_eq!(&status, b"HTTP/1.1 200");

    let asked = std::sync::Mutex::new(Vec::new());
    connections.close_unless(|peer| {
        asked.lock().unwrap().push(peer);
        true
    });
    let here = IpAddr::from(std::net::Ipv4Addr::LOCALHOST);
    assert_eq!(*asked.lock().unwrap(), [here], "kept by its peer");
    assert_eq!(connections.open().len(), 1);

    connections.close_unless(|_| false);
    let mut sent = Vec::new();
    let read = fetching.read_to_end(&mut sent);
    assert!(
        read.as_ref()
            .map_or_else(|err| err.kind() == io::ErrorKind::ConnectionReset, |_| true),
        "{read:?}"
    );
    assert!(sent.len() < LONG, "all sent");
    // Its place given back, or this waits on.
    connections.wait_for(0);
}

/// The head of an answer on `open`, a connection.
fn head(open: &mut impl Read) -> String {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        open.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    String::from_utf8(head).unwrap()
}

/// On one port, a request over TLS is answered as one without is, each
/// told apart for the handler: ranges, several on a connection, and bodies
/// of no known length, which end where they say.
#[test]
fn one_port_answers_with_tls_and_without() {
    let bytes: Vec<u8> = (0..=255).cycle().take(300_000).collect();
    let body = bytes.clone();
    let handler = Arc::new(move |request: &Request| match request.path.as_str() {
        "/secure" => Response::text("text/plain", request.secure.to_string()),
        "/stream" => Response::unmade("video/mp2t"),
        _ => Response::bytes("video/mp4", body.clone()),
    });
    let certificate = Certificate::new(HERE).unwrap();
    let pem = certificate.pem().to_owned();
    let server = serving_with(handler, Clock::system(), Some(certificate));
    let (address, connections) = (server.address(), server.connections());
    let url = |path: &str| format!("https://{address}/{path}");

    let (_, _, plain) = asked(address, "GET /secure HTTP/1.1\r\nConnection: close\r\n\r\n");
    assert_eq!(plain, b"false");
    let over = |path| crate::tests::try_get_proven(&pem, &url(path)).unwrap();
    assert_eq!(over("secure").body, b"true");
    assert_eq!(over("media").body, bytes);
    let stream = over("stream");
    assert_eq!((stream.status, stream.body.len()), (200, 0));

    // Two requests on one connection, the second of a range.
    let mut open = crate::tests::proven(&pem, &url(""));
    open.write_all(b"GET /secure HTTP/1.1\r\n\r\n").unwrap();
    assert!(head(&mut open).starts_with("HTTP/1.1 200"));
    open.read_exact(&mut [0; 4]).unwrap();
    open.write_all(b"GET /media HTTP/1.1\r\nRange: bytes=1000-1003\r\n\r\n")
        .unwrap();
    assert!(head(&mut open).starts_with("HTTP/1.1 206"));
    let mut four = [0; 4];
    open.read_exact(&mut four).unwrap();
    assert_eq!(four, bytes[1000..1004]);
    drop(open);
    connections.wait_for(0);
}

/// A server with another certificate than the one told isn't taken for it,
/// nor is one whose certificate is for another address; where there's none
/// to show, TLS isn't answered at all, and a plain request still is.
#[test]
fn only_the_certificate_told_is_taken() {
    let handler: Handler = Arc::new(|_: &Request| Response::status(200));
    let with = |certificate| serving_with(Arc::clone(&handler), Clock::system(), certificate);
    let refused = |server: &Listening, pem: &str| {
        let url = format!("https://{}/", server.address());
        crate::tests::try_get_proven(pem, &url).is_err()
    };
    let told = Certificate::new(HERE).unwrap();
    let another = with(Some(Certificate::new(HERE).unwrap()));
    assert!(refused(&another, told.pem()), "another's");

    let elsewhere = Certificate::new([192, 0, 2, 1].into()).unwrap();
    let pem = elsewhere.pem().to_owned();
    assert!(refused(&with(Some(elsewhere)), &pem), "another address's");

    let none = with(None);
    assert!(refused(&none, told.pem()), "none to show");
    assert!(answered(TcpStream::connect(none.address()).unwrap()));
}

/// A handshake that stops halfway is let go of once the first request's
/// time is over, as a request that does is; and one that isn't TLS after
/// all at once.
#[test]
fn a_handshake_takes_no_longer_than_a_first_request_may() {
    let clock = Clock::stepped(Instant::now());
    let handler = Arc::new(|_: &Request| Response::status(200));
    let certificate = Certificate::new(HERE).unwrap();
    let server = serving_with(handler, clock.clone(), Some(certificate));
    let (address, connections) = (server.address(), server.connections());
    // A record of 256 bytes said, none of them sent.
    let mut slow = taken(address, connections, 1);
    trickle(&mut slow, &[HANDSHAKE, 3, 1, 1, 0], &clock, IDLE / 100);
    clock.step(IDLE);
    slow.write_all(&[1]).ok();
    assert!(closed(&mut slow), "closed once its time is over");
    connections.wait_for(0);

    let mut nonsense = taken(address, connections, 1);
    nonsense.write_all(&[HANDSHAKE; 64]).unwrap();
    let mut said = Vec::new();
    let _ = nonsense.read_to_end(&mut said);
    assert!(!said.starts_with(b"HTTP"), "{said:?}");
    connections.wait_for(0);
}

/// A connection over TLS is kept open for its next request as long after
/// each answer as one without is.
#[test]
fn over_tls_each_request_has_its_own_time() {
    let clock = Clock::stepped(Instant::now());
    let handler = Arc::new(|_: &Request| Response::status(204));
    let certificate = Certificate::new(HERE).unwrap();
    let pem = certificate.pem().to_owned();
    let server = serving_with(handler, clock.clone(), Some(certificate));
    let mut open = crate::tests::proven(&pem, &format!("https://{}/", server.address()));
    for _ in 0..3 {
        // A byte at a time, as only a read after the time is over fails.
        for byte in b"GET / HTTP/1.1\r\n\r\n" {
            open.write_all(&[*byte]).unwrap();
        }
        assert!(head(&mut open).starts_with("HTTP/1.1 204"));
        clock.step(IDLE / 4 * 3);
    }
}
