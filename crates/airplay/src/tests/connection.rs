use std::cell::Cell;
use std::net::{Ipv4Addr, TcpListener};
use std::time::Instant;

use network::clock::Clock;

use super::*;

/// A receiver that reads the first request it's sent, then answers as
/// `answer` does.
fn receiver(answer: impl FnOnce(&mut TcpStream) + Send + 'static) -> SocketAddr {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        Reader::default().read(&mut stream).unwrap().unwrap();
        answer(&mut stream);
    });
    address
}

/// A receiver on a clock a test steps: each byte of its answer comes
/// `every` after the last, and what it's sent it takes at once, or never.
/// A read or write with less than that left of its wait waits all of it
/// and times out, as a socket's does.
struct Slow {
    answer: Vec<u8>,
    clock: Clock,
    every: Duration,
    takes: bool,
    /// The wait the last read or write was given.
    wait: Cell<Option<Duration>>,
}

impl Slow {
    fn new(clock: &Clock, every: Duration, answer: &[u8]) -> Self {
        Self {
            answer: answer.to_vec(),
            clock: clock.clone(),
            every,
            takes: true,
            wait: Cell::default(),
        }
    }

    /// Wait the whole of the wait given, if there's one: timed out.
    fn time_out(&self) -> std::io::Error {
        self.clock.step(self.wait.get().unwrap_or_default());
        std::io::ErrorKind::WouldBlock.into()
    }
}

impl Read for Slow {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.answer.is_empty() || buf.is_empty() {
            return Ok(0);
        }
        if self.wait.get().is_some_and(|wait| wait < self.every) {
            return Err(self.time_out());
        }
        self.clock.step(self.every);
        buf[0] = self.answer.remove(0);
        Ok(1)
    }
}

impl Write for Slow {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.takes {
            Ok(buf.len())
        } else {
            Err(self.time_out())
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl ReadTimeout for Slow {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.wait.set(timeout);
        Ok(())
    }
}

impl WriteTimeout for Slow {
    fn set_write_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.wait.set(timeout);
        Ok(())
    }
}

const ANSWER: &[u8] = b"RTSP/1.0 200 OK\r\nCSeq: 1\r\nContent-Length: 0\r\n\r\n";

/// `link`'s answer to a request, and how long it took on `clock`.
fn answered(mut link: Link<Slow>, clock: &Clock) -> (Result<Response>, Duration) {
    let start = clock.now();
    let request = Message {
        start: "OPTIONS * RTSP/1.0".into(),
        headers: vec![("CSeq".into(), "1".into())],
        body: Vec::new(),
    };
    let answer = round_trip(&mut link, &mut Reader::default(), &request.encode());
    (answer, clock.now() - start)
}

fn timed_out(answer: &Result<Response>) -> bool {
    matches!(
        answer,
        Err(Error::Io(err))
            if matches!(err.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut)
    )
}

/// A receiver that stops reading holds a request no longer than an
/// answer may take.
#[test]
fn a_receiver_that_stops_reading_holds_a_request_no_longer_than_an_answer() {
    let clock = Clock::stepped(Instant::now());
    let mut stopped = Slow::new(&clock, Duration::ZERO, ANSWER);
    stopped.takes = false;
    let link = Link::Plain(Deadline::with_clock(stopped, clock.clone()));
    let (answer, took) = answered(link, &clock);
    assert!(timed_out(&answer), "{answer:?}");
    assert_eq!(took, REPLY_TIMEOUT);
}

/// Over TCP, the socket is told to wait no longer than the time left on
/// the connection's clock, for a request to go and for its answer to
/// come: on a clock the test never steps, all of an answer's time. So a
/// receiver that takes the connection and reads none of it, or never
/// answers, is given up on by the socket then.
#[test]
fn over_tcp_the_socket_waits_no_longer_than_the_time_left() {
    let address = receiver(|stream| {
        let _ = stream.write_all(ANSWER);
    });
    let mut connection =
        Connection::open_with_clock(&[address], Clock::stepped(Instant::now())).unwrap();
    let socket = connection.tcp().unwrap().try_clone().unwrap();
    assert_eq!(socket.write_timeout().unwrap(), None, "none till it's sent");
    assert_eq!(
        connection
            .send(&Request::rtsp("OPTIONS", "*"))
            .unwrap()
            .status(),
        200
    );
    assert_eq!(socket.write_timeout().unwrap(), Some(REPLY_TIMEOUT));
    assert_eq!(socket.read_timeout().unwrap(), Some(REPLY_TIMEOUT));
}

#[test]
fn an_answer_longer_than_any_may_be_is_an_error() {
    let address = receiver(|stream| {
        let _ = stream.write_all(
            b"RTSP/1.0 200 OK\r\nCSeq: 1\r\nContent-Length: 18446744073709551615\r\n\r\n",
        );
    });
    let mut connection = Connection::open(&[address]).unwrap();
    assert!(connection.send(&Request::rtsp("OPTIONS", "*")).is_err());
}

#[test]
fn an_answer_past_the_most_a_body_may_be_is_an_error_though_it_all_comes() {
    let address = receiver(|stream| {
        let length = 1024 * 1024 + 1;
        let head = format!("RTSP/1.0 200 OK\r\nCSeq: 1\r\nContent-Length: {length}\r\n\r\n");
        let mut answer = head.into_bytes();
        answer.resize(answer.len() + length, b'x');
        let _ = stream.write_all(&answer);
    });
    let mut connection = Connection::open(&[address]).unwrap();
    assert!(connection.send(&Request::rtsp("OPTIONS", "*")).is_err());
}

/// An answer sent a byte at a time, each well within the wait but never
/// the whole of it, takes no longer than a whole one may; one whose last
/// byte comes as that runs out is read.
#[test]
fn an_answer_sent_a_byte_at_a_time_takes_no_longer_than_a_whole_one_may() {
    let clock = Clock::stepped(Instant::now());
    let mut never_whole = b"RTSP/1.0 200 OK\r\n".to_vec();
    never_whole.resize(1000, b'X');
    let slow = Slow::new(&clock, REPLY_TIMEOUT / 20, &never_whole);
    let (answer, took) = answered(
        Link::Plain(Deadline::with_clock(slow, clock.clone())),
        &clock,
    );
    assert!(timed_out(&answer), "{answer:?}");
    assert_eq!(took, REPLY_TIMEOUT);

    let every = REPLY_TIMEOUT / ANSWER.len() as u32;
    let slow = Slow::new(&clock, every, ANSWER);
    let (answer, took) = answered(
        Link::Plain(Deadline::with_clock(slow, clock.clone())),
        &clock,
    );
    assert_eq!(answer.unwrap().status(), 200);
    assert_eq!(took, every * ANSWER.len() as u32);
}

#[test]
fn an_answer_to_another_request_is_refused_and_the_connection_let_go() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let receiver = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut reader = Reader::default();
        reader.read(&mut stream).unwrap().unwrap();
        stream
            .write_all(b"RTSP/1.0 200 OK\r\nCSeq: 7\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
        // Whether the sender closed the connection.
        reader.read(&mut stream).is_ok_and(|next| next.is_none())
    });
    let mut connection = Connection::open(&[address]).unwrap();
    assert!(matches!(
        connection.send(&Request::rtsp("OPTIONS", "*")),
        Err(Error::Protocol(_))
    ));
    assert!(matches!(
        connection.send(&Request::rtsp("OPTIONS", "*")),
        Err(Error::Io(err)) if err.kind() == std::io::ErrorKind::NotConnected
    ));
    assert!(receiver.join().unwrap(), "the connection is still open");
}

/// Encrypted, the frame the answer comes in is read as one: each byte
/// of it may not have all the time left afresh. One whose last byte comes
/// as the time runs out is read.
#[test]
fn an_encrypted_answer_sent_a_byte_at_a_time_takes_no_longer_either() {
    let keys = channel::control(b"a secret both sides have");
    let mut frame = Sealed::new(Vec::new(), keys.swapped());
    frame.write_all(ANSWER).unwrap();
    let frame = frame.get_ref().clone();
    assert!(frame.len() > 20, "longer than the time has bytes");
    let clock = Clock::stepped(Instant::now());
    let sealed = |every| {
        let slow = Slow::new(&clock, every, &frame);
        Link::Sealed(Sealed::new(Deadline::with_clock(slow, clock.clone()), keys))
    };
    let (answer, took) = answered(sealed(REPLY_TIMEOUT / 20), &clock);
    assert!(timed_out(&answer), "{answer:?}");
    assert_eq!(took, REPLY_TIMEOUT);

    let every = REPLY_TIMEOUT / frame.len() as u32;
    let (answer, took) = answered(sealed(every), &clock);
    assert_eq!(answer.unwrap().status(), 200);
    assert_eq!(took, every * frame.len() as u32);
}

#[test]
fn connects_at_the_first_address_that_takes_it() {
    let closed = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let open = listener.local_addr().unwrap();
    let connection = Connection::open(&[closed, open]).unwrap();
    assert_eq!(connection.remote, open);
    assert!(Connection::open(&[closed]).is_err());
    assert!(Connection::open(&[]).is_err());
}

#[test]
fn an_answer_nested_deeper_than_any_may_be_is_an_error() {
    let answer = |levels: usize| {
        Message {
        start: "RTSP/1.0 200 OK".into(),
        headers: Vec::new(),
        body: format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>a</key>{}<integer>7</integer>{}</dict></plist>",
            "<array>".repeat(levels),
            "</array>".repeat(levels),
        )
        .into_bytes(),
    }
    };
    assert!(answer(31).dictionary().is_ok());
    assert!(answer(32).dictionary().is_err());
}
