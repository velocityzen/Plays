use std::cell::RefCell;
use std::net::{Ipv4Addr, TcpListener};
use std::sync::mpsc;
use std::thread;

use super::*;

/// Reads at most `step` bytes at a time, as a slow network gives them.
pub(super) struct Trickle<'a> {
    pub(super) bytes: &'a [u8],
    pub(super) step: usize,
}

impl Read for Trickle<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = buf.len().min(self.step).min(self.bytes.len());
        buf[..n].copy_from_slice(&self.bytes[..n]);
        self.bytes = &self.bytes[n..];
        Ok(n)
    }
}

pub(super) fn read(wire: &[u8], to_end: bool) -> io::Result<Option<Message>> {
    Reader::default().read(wire, to_end)
}

#[test]
fn heads_have_headers_whatever_their_case() {
    let head = Head::parse(
        "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age = 1800\r\nLocation:http://a/b\r\n\r\n",
    )
    .unwrap();
    assert_eq!(head.status(), Some(200));
    assert_eq!(head.header("cache-control"), Some("max-age = 1800"));
    assert_eq!(head.header("LOCATION"), Some("http://a/b"));
    let search = Head::parse("M-SEARCH * HTTP/1.1\nST: ssdp:all\n").unwrap();
    assert_eq!(search.request(), Some(("M-SEARCH", "*")));
    assert_eq!(search.status(), None);
}

#[test]
fn what_came_past_the_last_message_is_left_for_what_follows_it() {
    let wire = b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n\r\n\x82\x01a";
    let mut reader = Reader::default();
    let mut stream = &wire[..];
    let said = reader.read(&mut stream, false).unwrap().unwrap();
    assert_eq!(said.head.status(), Some(101));
    assert_eq!(reader.left(), b"\x82\x01a");
    assert!(Reader::default().left().is_empty());
}

#[test]
fn messages_one_after_another_keep_what_came_past_each() {
    let wire = b"RTSP/1.0 200 OK\r\nCSeq: 1\r\nContent-Length: 5\r\n\r\nhello\
                     POST /feedback RTSP/1.0\r\nCSeq: 2\r\n\r\n";
    for step in [1, 7, wire.len()] {
        let mut stream = Trickle { bytes: wire, step };
        let mut reader = Reader::default();
        let first = reader.read(&mut stream, false).unwrap().unwrap();
        assert_eq!(first.head.start, "RTSP/1.0 200 OK");
        assert_eq!(first.header("cseq"), Some("1"));
        assert_eq!(first.body, b"hello");
        let second = reader.read(&mut stream, false).unwrap().unwrap();
        assert_eq!(second.head.start, "POST /feedback RTSP/1.0");
        assert_eq!(second.header("CSeq"), Some("2"));
        assert!(second.body.is_empty());
        assert!(reader.read(&mut stream, false).unwrap().is_none());
    }
}

#[test]
fn lines_may_end_in_lf_alone_and_blank_ones_before_a_message_are_skipped() {
    let message = read(
        b"\r\n\n  \r\nHTTP/1.1 200 OK\nContent-Length: 2\n\nhi",
        false,
    )
    .unwrap()
    .unwrap();
    assert_eq!(message.head.status(), Some(200));
    assert_eq!(message.header("Content-Length"), Some("2"));
    assert_eq!(message.body, b"hi");
    assert!(read(b"\r\n\r\n", false).unwrap().is_none(), "no message");
}

#[test]
fn a_chunked_body_is_put_together() {
    let wire = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n\
                     5;x=y\r\nhello\r\n6\r\n world\r\n0\r\nExpires: never\r\n\r\nnext";
    let mut stream = &wire[..];
    let mut reader = Reader::default();
    let message = reader.read(&mut stream, false).unwrap().unwrap();
    assert_eq!(message.text(), "hello world");
    assert!(
        reader.read(&mut stream, false).is_err(),
        "the trailer's taken, and what's after is no message"
    );
}

#[test]
fn a_body_without_a_length_runs_to_the_end_only_when_asked() {
    let wire = b"HTTP/1.0 200 OK\r\n\r\nuntil it closes";
    assert_eq!(read(wire, true).unwrap().unwrap().text(), "until it closes");
    let mut stream = &wire[..];
    let mut reader = Reader::default();
    assert!(
        reader
            .read(&mut stream, false)
            .unwrap()
            .unwrap()
            .body
            .is_empty()
    );
    assert!(
        reader.read(&mut stream, false).is_err(),
        "what follows is no message"
    );
}

#[test]
fn a_stream_ending_partway_is_an_error_and_between_messages_is_none() {
    assert!(read(b"", false).unwrap().is_none());
    assert!(read(b"HTTP/1.1 200 OK\r\nServer: x", false).is_err());
    assert!(read(b"HTTP/1.1 200 OK\r\nServer: x\r\n", false).is_err());
    assert!(read(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nshort", false).is_err());
    let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhel";
    assert!(read(chunked, false).is_err());
    assert_eq!(
        Message::read(&b""[..], true).unwrap_err().kind(),
        io::ErrorKind::UnexpectedEof,
        "one message is to come"
    );
}

#[test]
fn a_length_that_isnt_a_number_or_is_past_the_most_is_an_error() {
    for length in ["18446744073709551615", "18446744073709551616", "-1", "ten"] {
        let wire = format!("RTSP/1.0 200 OK\r\nContent-Length: {length}\r\n\r\n");
        assert!(read(wire.as_bytes(), false).is_err(), "{length}");
    }
    let at_most = format!("HTTP/1.1 200 OK\r\nContent-Length: {MAX_BODY}\r\n\r\n");
    let mut wire = at_most.into_bytes();
    wire.resize(wire.len() + MAX_BODY, b'x');
    assert_eq!(read(&wire, false).unwrap().unwrap().body.len(), MAX_BODY);
    let over = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
        MAX_BODY + 1
    );
    let mut wire = over.into_bytes();
    wire.resize(wire.len() + MAX_BODY + 1, b'x');
    assert!(read(&wire, false).is_err(), "a byte past the most");
}

#[test]
fn a_body_to_the_end_past_the_most_is_an_error_not_cut_short() {
    let mut wire = b"HTTP/1.0 200 OK\r\n\r\n".to_vec();
    wire.resize(wire.len() + MAX_BODY, b'x');
    assert_eq!(read(&wire, true).unwrap().unwrap().body.len(), MAX_BODY);
    wire.push(b'x');
    assert!(read(&wire, true).is_err());
}

#[test]
fn chunks_too_long_are_errors() {
    let head = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n";
    let huge = format!("{head}5\r\nhello\r\nfffffffffffffffc\r\n");
    assert!(read(huge.as_bytes(), false).is_err(), "past what counts");
    let mut over = format!("{head}{:x}\r\n", MAX_BODY + 1).into_bytes();
    over.extend([0; 64]);
    assert!(
        read(&over, false).is_err(),
        "a byte past the most a body may be"
    );
    let mut two = format!("{head}{MAX_BODY:x}\r\n").into_bytes();
    two.resize(two.len() + MAX_BODY, b'x');
    two.extend(b"\r\n1\r\nx\r\n0\r\n\r\n");
    assert!(read(&two, false).is_err(), "together past the most");
    assert!(read(format!("{head}zz\r\n").as_bytes(), false).is_err());
}

#[test]
fn a_head_past_the_most_is_an_error() {
    let mut long = b"HTTP/1.1 200 OK\r\nX-Long: ".to_vec();
    long.resize(MAX_HEAD + 1, b'x');
    long.extend(b"\r\n\r\n");
    assert!(read(&long, false).is_err(), "one line too long");
    let mut many = b"HTTP/1.1 200 OK\r\n".to_vec();
    while many.len() <= MAX_HEAD {
        many.extend(b"X-Short: x\r\n");
    }
    many.extend(b"\r\n");
    assert!(read(&many, false).is_err(), "too many lines");
    let mut blank = vec![b'\n'; MAX_HEAD + 1];
    blank.extend(b"HTTP/1.1 200 OK\r\n\r\n");
    assert!(read(&blank, false).is_err(), "too many blank lines first");
}

/// A device on a clock a test steps: each byte it sends, or takes, comes
/// `every` after the last, as a slow one's do. A read or write that has
/// less than that left of the wait it's given waits all of it and times
/// out, as a socket's does. It keeps the waits it's given.
struct Slow {
    sends: Vec<u8>,
    takes: bool,
    taken: Vec<u8>,
    clock: Clock,
    every: Duration,
    waits: RefCell<Vec<Duration>>,
}

impl Slow {
    fn new(clock: &Clock, every: Duration) -> Self {
        Self {
            sends: Vec::new(),
            takes: true,
            taken: Vec::new(),
            clock: clock.clone(),
            every,
            waits: RefCell::default(),
        }
    }

    fn sending(self, sends: &[u8]) -> Self {
        Self {
            sends: sends.to_vec(),
            ..self
        }
    }

    /// A byte's time on, or the whole wait if that's shorter: whether it
    /// came in time.
    fn wait(&self) -> io::Result<()> {
        let wait = self.waits.borrow().last().copied();
        match wait {
            Some(wait) if wait < self.every => {
                self.clock.step(wait);
                Err(io::ErrorKind::WouldBlock.into())
            }
            _ => {
                self.clock.step(self.every);
                Ok(())
            }
        }
    }
}

impl Read for Slow {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.sends.is_empty() || buf.is_empty() {
            return Ok(0);
        }
        self.wait()?;
        buf[0] = self.sends.remove(0);
        Ok(1)
    }
}

impl Write for Slow {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if !self.takes {
            let wait = self.waits.borrow().last().copied().unwrap_or_default();
            self.clock.step(wait);
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.wait()?;
        self.taken.extend(buf.first());
        Ok(buf.len().min(1))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl ReadTimeout for Slow {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.waits.borrow_mut().extend(timeout);
        Ok(())
    }
}

impl WriteTimeout for Slow {
    fn set_write_timeout(&self, timeout: Option<Duration>) -> io::Result<()> {
        self.waits.borrow_mut().extend(timeout);
        Ok(())
    }
}

const MS: Duration = Duration::from_millis(1);

/// A head sent a byte at a time, each well within the wait but never the
/// whole of it, takes no longer than the deadline, each read waiting only
/// as long as is left.
#[test]
fn a_message_sent_a_byte_at_a_time_takes_no_longer_than_its_deadline() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let mut never_whole = b"HTTP/1.1 200 OK\r\n".to_vec();
    never_whole.resize(1000, b'X');
    let slow = Slow::new(&clock, MS * 50).sending(&never_whole);
    let mut stream = Deadline::with_clock(slow, clock.clone());
    stream.start(MS * 500);
    let read = Reader::default().read(&mut stream, true);
    assert_eq!(read.unwrap_err().kind(), io::ErrorKind::TimedOut);
    assert_eq!(clock.now() - start, MS * 500, "no longer than its deadline");
    let waits: Vec<Duration> = (1..=10).rev().map(|n| MS * 50 * n).collect();
    assert_eq!(*stream.get_ref().waits.borrow(), waits);
}

/// Each deadline started on a clock a test steps is counted on it, so a
/// test can step it once what that times is under way; one made with no
/// deadline isn't, nor one on the system's clock.
#[test]
fn each_deadline_started_is_counted_on_its_clock() {
    let clock = Clock::stepped(Instant::now());
    let mut stream = Deadline::with_clock(std::io::empty(), clock.clone());
    assert_eq!(clock.deadlines(), 0, "none yet");
    stream.start(MS);
    assert_eq!(clock.deadlines(), 1);
    stream.start_from(clock.now(), MS);
    let _new = Deadline::with_clock(std::io::empty(), clock.clone());
    assert_eq!(clock.deadlines(), 2, "each started, and only those");
    clock.until_deadlines(2);

    let system = Clock::system();
    Deadline::with_clock(std::io::empty(), system.clone()).start(MS);
    assert_eq!(system.deadlines(), 0);
    system.until_deadlines(1);
}

/// A message whose last byte comes as the deadline does is read whole;
/// one whose last byte would come a moment after isn't.
#[test]
fn a_message_ending_at_its_deadline_is_read_and_a_moment_after_isnt() {
    let message = b"RTSP/1.0 200 OK\r\nContent-Length: 5\r\n\r\nhello";
    let all = MS * 10 * message.len() as u32;
    for (within, whole) in [(all, true), (all - MS, false)] {
        let start = Instant::now();
        let clock = Clock::stepped(start);
        let slow = Slow::new(&clock, MS * 10).sending(message);
        let mut stream = Deadline::with_clock(slow, clock.clone());
        stream.start(within);
        let read = Reader::default().read(&mut stream, false);
        if whole {
            assert_eq!(read.unwrap().unwrap().text(), "hello");
        } else {
            let err = read.unwrap_err().kind();
            assert!(
                matches!(err, io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut),
                "{err:?}"
            );
        }
        assert_eq!(clock.now() - start, within, "within {within:?}");
    }
}

/// A write to a stream that stops taking it, or takes a little at a time
/// as one timing out on Linux does, ends by the deadline.
#[test]
fn a_write_to_a_stream_that_stops_taking_it_ends_by_the_deadline() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let mut stopped = Slow::new(&clock, MS * 100);
    stopped.takes = false;
    let mut stream = Deadline::with_clock(stopped, clock.clone());
    stream.start(MS * 300);
    let err = stream.write_all(&[b'x'; 64]).unwrap_err().kind();
    assert_eq!(err, io::ErrorKind::WouldBlock);
    assert_eq!(clock.now() - start, MS * 300);

    let start = clock.now();
    let mut stream = Deadline::with_clock(Slow::new(&clock, MS * 100), clock.clone());
    stream.start(MS * 300);
    let err = stream.write_all(&[b'x'; 64]).unwrap_err().kind();
    assert_eq!(err, io::ErrorKind::TimedOut);
    assert_eq!(clock.now() - start, MS * 300);
    assert_eq!(stream.get_ref().taken, b"xxx", "as much as it took in time");
    assert_eq!(
        *stream.get_ref().waits.borrow(),
        [MS * 300, MS * 200, MS * 100]
    );
}

/// Unset, reads wait as long as the stream's own timeouts say; started
/// again, a deadline counts from then.
#[test]
fn a_deadline_started_again_counts_from_then() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let two = b"RTSP/1.0 200 OK\r\n\r\nRTSP/1.0 200 OK\r\n\r\n";
    let slow = Slow::new(&clock, Duration::ZERO).sending(two);
    let mut stream = Deadline::with_clock(slow, clock.clone());
    let mut reader = Reader::default();
    assert!(reader.read(&mut stream, false).unwrap().is_some());
    assert!(stream.get_ref().waits.borrow().is_empty(), "none set");
    stream.start(MS * 100);
    clock.step(MS * 100);
    let late = reader.read(&mut stream, false).unwrap_err().kind();
    assert_eq!(late, io::ErrorKind::TimedOut);
    stream.start(MS * 100);
    clock.step(MS * 99);
    assert!(reader.read(&mut stream, false).unwrap().is_some());
    assert_eq!(stream.get_ref().waits.borrow().last(), Some(&MS));
}

/// A deadline started from a time read before counts from that time, not
/// from when it's started: reads wait only what's left of it.
#[test]
fn a_deadline_started_from_a_time_before_counts_from_it() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let slow = Slow::new(&clock, Duration::ZERO).sending(b"RTSP/1.0 200 OK\r\n\r\n");
    clock.step(MS * 40);
    let mut stream = Deadline::with_clock(slow, clock.clone());
    stream.start_from(start, MS * 100);
    assert!(
        Reader::default()
            .read(&mut stream, false)
            .unwrap()
            .is_some()
    );
    let waits = stream.get_ref().waits.borrow();
    assert!(!waits.is_empty(), "each read waits");
    assert!(waits.iter().all(|&wait| wait == MS * 60), "{waits:?}");
}

/// A deadline started from a time already as far back as it allows is
/// over: the first read fails at once, waiting for nothing.
#[test]
fn a_deadline_started_from_a_time_already_past_it_is_over() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let slow = Slow::new(&clock, Duration::ZERO).sending(b"RTSP/1.0 200 OK\r\n\r\n");
    clock.step(MS * 100);
    let mut stream = Deadline::with_clock(slow, clock.clone());
    stream.start_from(start, MS * 100);
    let late = Reader::default()
        .read(&mut stream, false)
        .unwrap_err()
        .kind();
    assert_eq!(late, io::ErrorKind::TimedOut);
    assert!(stream.get_ref().waits.borrow().is_empty(), "none waited");
    assert_eq!(clock.now() - start, MS * 100, "no time gone");
}

/// A TCP stream's own reads are told to wait only as long as is left.
#[test]
fn a_tcp_streams_reads_wait_only_as_long_as_is_left() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let (read, told) = mpsc::channel();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.write_all(b"RTSP/1.0 200 OK\r\n\r\n").unwrap();
        // The second once the first is read, so it's read apart.
        told.recv().unwrap();
        stream.write_all(b"RTSP/1.0 200 OK\r\n\r\n").unwrap();
        stream
    });
    let tcp = TcpStream::connect(address).unwrap();
    let clock = Clock::stepped(Instant::now());
    let mut stream = Deadline::with_clock(&tcp, clock.clone());
    let mut reader = Reader::default();
    stream.start(Duration::from_secs(60));
    assert!(reader.read(&mut stream, false).unwrap().is_some());
    assert_eq!(tcp.read_timeout().unwrap(), Some(Duration::from_secs(60)));
    clock.step(Duration::from_secs(45));
    read.send(()).unwrap();
    assert!(reader.read(&mut stream, false).unwrap().is_some());
    assert_eq!(tcp.read_timeout().unwrap(), Some(Duration::from_secs(15)));
    drop(server.join().unwrap());
}
