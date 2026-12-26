use super::*;

/// A connection whose other end said all it's to say, and what's written
/// to it.
struct Said {
    read: io::Cursor<Vec<u8>>,
    written: Vec<u8>,
}

impl Said {
    fn new(said: &str) -> Self {
        Self {
            read: io::Cursor::new(said.as_bytes().to_vec()),
            written: Vec::new(),
        }
    }
}

impl Read for Said {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.read.read(buf)
    }
}

impl Write for Said {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.written.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// All that `end` reads of `bytes`, or what's wrong with them.
pub(super) fn read(end: End, bytes: &[u8]) -> io::Result<Vec<Incoming>> {
    let mut frames = Frames::new(end, Vec::new());
    let mut stream = bytes;
    let mut read = Vec::new();
    while let Some(incoming) = frames.next(&mut stream)? {
        read.push(incoming);
    }
    Ok(read)
}

fn message(text: &str) -> Incoming {
    Incoming::Message(text.into())
}

#[test]
fn a_key_is_answered_as_the_standards_own_is() {
    assert_eq!(
        answer("dGhlIHNhbXBsZSBub25jZQ=="),
        "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
    );
}

#[test]
fn a_websocket_asked_for_is_given() {
    let mut asked = Said::new("");
    assert!(connect(&mut asked, "192.0.2.7:9330", "/api").is_err());
    let request = String::from_utf8(asked.written).unwrap();
    assert!(request.starts_with("GET /api HTTP/1.1\r\nHost: 192.0.2.7:9330\r\n"));
    let mut given = Said::new(&request);
    accept(&mut given).unwrap();
    let answered = String::from_utf8(given.written).unwrap();
    assert!(answered.starts_with("HTTP/1.1 101 "));
}

#[test]
fn one_refused_or_answered_for_another_key_isnt_taken() {
    for said in [
        "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n",
        "HTTP/1.1 101 Switching Protocols\r\n\r\n",
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n",
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\
         Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n",
        "",
    ] {
        assert!(
            connect(&mut Said::new(said), "host", "/").is_err(),
            "{said}"
        );
    }
    let plain = "GET / HTTP/1.1\r\nSec-WebSocket-Key: a\r\n\r\n";
    assert!(accept(&mut Said::new(plain)).is_err());
}

#[test]
fn what_comes_with_the_handshake_isnt_lost() {
    let asked = "GET / HTTP/1.1\r\nUpgrade: WebSocket\r\nSec-WebSocket-Key: a\r\n\r\n";
    let mut stream = Said::new(asked);
    let first = framed(true, TEXT, Some([1, 2, 3, 4]), b"first");
    stream.read.get_mut().extend(first);
    let mut frames = accept(&mut stream).unwrap();
    let next = frames.next(&mut stream).unwrap();
    assert_eq!(next, Some(message("first")));
}

#[test]
fn a_clients_frames_are_masked_and_a_servers_arent() {
    let clients = frame(End::Client, Outgoing::Message(b"hello"));
    assert_eq!(clients[..2], [0x82, 0x85]);
    assert_eq!(read(End::Server, &clients).unwrap(), [message("hello")]);
    assert!(read(End::Client, &clients).is_err());
    let servers = frame(End::Server, Outgoing::Message(b"hello"));
    assert_eq!(servers, b"\x82\x05hello");
    assert_eq!(read(End::Client, &servers).unwrap(), [message("hello")]);
    assert!(read(End::Server, &servers).is_err());
}

#[test]
fn a_message_in_pieces_is_one_with_pings_between_them() {
    let mut bytes = framed(false, TEXT, None, b"one ");
    bytes.extend(frame(End::Server, Outgoing::Ping(b"?")));
    bytes.extend(framed(false, CONTINUATION, None, b"whole "));
    bytes.extend(framed(true, PONG, None, b""));
    bytes.extend(framed(true, CONTINUATION, None, b"message"));
    bytes.extend(frame(End::Server, Outgoing::Close));
    assert_eq!(
        read(End::Client, &bytes).unwrap(),
        [
            Incoming::Ping(b"?".to_vec()),
            message("one whole message"),
            Incoming::Close,
        ]
    );
}

#[test]
fn frames_that_break_the_rules_are_errors() {
    let started = framed(false, TEXT, None, b"a");
    let long = [0x82, 127, 0, 0, 0, 1, 0, 0, 0, 0];
    for (bytes, why) in [
        (vec![0xc2, 0], "extended"),
        (vec![0x83, 0], "known kind"),
        (framed(true, CONTINUATION, None, b"a"), "no message"),
        ([started.clone(), started.clone()].concat(), "inside"),
        (framed(false, PING, None, b""), "control"),
        (framed(true, PING, None, &[0; 126]), "control"),
        (long.to_vec(), "too long"),
    ] {
        let wrong = read(End::Client, &bytes).unwrap_err();
        assert_eq!(wrong.kind(), io::ErrorKind::InvalidData, "{wrong}");
        assert!(wrong.to_string().contains(why), "{wrong}");
    }
}

#[test]
fn a_message_that_never_ends_is_too_long() {
    let piece = vec![0; MAX_MESSAGE / 2];
    let mut bytes = framed(false, BINARY, None, &piece);
    bytes.extend(framed(false, CONTINUATION, None, &piece));
    bytes.extend(framed(false, CONTINUATION, None, b"a"));
    let wrong = read(End::Client, &bytes).unwrap_err();
    assert!(wrong.to_string().contains("too long"), "{wrong}");
}

#[test]
fn a_stream_cut_inside_a_frame_is_an_error() {
    let whole = framed(true, TEXT, None, &[7; 300]);
    for cut in [1, 3, 4, 200] {
        let wrong = read(End::Client, &whole[..cut]).unwrap_err();
        assert_eq!(wrong.kind(), io::ErrorKind::UnexpectedEof, "at {cut}");
    }
    assert_eq!(read(End::Client, &[]).unwrap(), []);
}
