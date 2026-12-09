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
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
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
    let (address, _) = serving(Arc::new(move |request: &Request| {
        if request.method == Method::Options {
            return Response::status(204);
        }
        Response::bytes("video/mp4", bytes.clone())
    }));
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

/// A server on this computer answering every request with 200.
fn server() -> std::net::SocketAddr {
    serving(Arc::new(|_: &Request| Response::status(200))).0
}

/// A server on this computer answering every request as `handler` does,
/// and its connections.
fn serving(handler: Handler) -> (std::net::SocketAddr, Arc<Connections>) {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let connections = Arc::<Connections>::default();
    thread::spawn({
        let connections = Arc::clone(&connections);
        move || {
            serve(
                listener,
                handler,
                |_| true,
                connections,
                Arc::new(AtomicBool::new(false)),
            )
        }
    });
    (address, connections)
}

/// Whether a request on `stream` is answered, rather than the
/// connection closed.
fn answered(mut stream: TcpStream) -> bool {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let asked = stream.write_all(b"GET / HTTP/1.1\r\nConnection: close\r\n\r\n");
    let mut response = Vec::new();
    let _ = stream.read_to_end(&mut response);
    asked.is_ok() && response.starts_with(b"HTTP/1.1 200")
}

/// One device's connections past the most it may have at once are closed;
/// once one of its own closes, it's served again.
#[test]
fn connections_past_the_most_served_at_once_are_closed() {
    let address = server();
    let open: Vec<_> = (0..MAX_PER_PEER)
        .map(|_| TcpStream::connect(address).unwrap())
        .collect();
    assert!(
        !answered(TcpStream::connect(address).unwrap()),
        "one too many is closed"
    );
    // Their threads see them closed, and give their places back.
    drop(open);
    let start = Instant::now();
    while !answered(TcpStream::connect(address).unwrap()) {
        assert!(start.elapsed() < IDLE * 5, "no place came free");
        thread::sleep(Duration::from_millis(20));
    }
}

/// A connection to this computer's server, and the server's end of it.
fn connected(listener: &TcpListener) -> (TcpStream, TcpStream) {
    let ours = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    (ours, listener.accept().unwrap().0)
}

/// One device holding as many connections as it may keeps no other out,
/// though all of them together are capped; a place a device gave back is
/// taken again, by it or another.
#[test]
fn one_device_takes_no_more_than_its_share_of_the_connections() {
    let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).unwrap();
    let connections = Arc::<Connections>::default();
    let device = |n: u8| IpAddr::from([192, 0, 2, n]);
    let mut held = Vec::new();
    let mut take = |peer| {
        let (ours, theirs) = connected(&listener);
        let slot = connections.take(&theirs, peer);
        held.push(ours);
        slot
    };
    let greedy: Vec<_> = (0..MAX_PER_PEER).map(|_| take(device(1))).collect();
    assert!(greedy.iter().all(Option::is_some));
    assert!(take(device(1)).is_none(), "past its share");
    let others: Vec<_> = (MAX_PER_PEER..MAX_CONNECTIONS)
        .map(|n| take(device(n as u8 + 2)))
        .collect();
    assert!(
        others.iter().all(Option::is_some),
        "the others still served"
    );
    assert_eq!(connections.len(), MAX_CONNECTIONS);
    assert!(take(device(99)).is_none(), "past them all");
    drop(others);
    assert!(take(device(99)).is_some(), "a place given back");
    assert!(take(device(1)).is_none(), "still past its share");
    drop(greedy);
    assert!(take(device(1)).is_some(), "its own given back");
}

#[test]
fn a_head_sent_a_byte_at_a_time_takes_no_longer_than_a_whole_one_may() {
    let address = server();
    let stream = TcpStream::connect(address).unwrap();
    let mut writer = stream.try_clone().unwrap();
    // Each byte comes well within the time a read waits.
    thread::spawn(move || {
        let head = b"GET / HTTP/1.1\r\nX-Slow: ".iter();
        for byte in head.chain(std::iter::repeat(&b'a')).take(40) {
            if writer.write_all(&[*byte]).is_err() {
                break;
            }
            thread::sleep(IDLE / 4);
        }
    });
    let start = Instant::now();
    let mut reader = stream;
    reader.set_read_timeout(Some(IDLE * 5)).unwrap();
    let closed = match reader.read(&mut [0; 64]) {
        Ok(n) => n == 0,
        Err(err) => !matches!(
            err.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
        ),
    };
    assert!(closed, "still open after {:?}", start.elapsed());
    assert!(
        start.elapsed() < IDLE * 2,
        "closed after {:?}",
        start.elapsed()
    );
}

/// A connection closed as its peer is no longer served stops what it was
/// sending, and gives its place back.
#[test]
fn a_connection_closed_sends_no_more() {
    const LONG: usize = 64 << 20;
    let body = Arc::new(vec![0; LONG]);
    let (address, connections) = serving(Arc::new(move |_: &Request| {
        Response::bytes("video/mp4", Arc::clone(&body))
    }));
    let mut fetching = TcpStream::connect(address).unwrap();
    // Before it's closed: macOS takes no options on a socket reset.
    fetching
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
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
    assert_eq!(connections.len(), 1);

    connections.close_unless(|_| false);
    let mut sent = Vec::new();
    let read = fetching.read_to_end(&mut sent);
    assert!(
        read.as_ref()
            .map_or_else(|err| err.kind() == io::ErrorKind::ConnectionReset, |_| true),
        "{read:?}"
    );
    assert!(sent.len() < LONG, "all sent");
    let start = Instant::now();
    while connections.len() > 0 {
        assert!(start.elapsed() < Duration::from_secs(5), "its place kept");
        thread::sleep(Duration::from_millis(20));
    }
}
