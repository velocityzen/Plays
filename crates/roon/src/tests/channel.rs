use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, TcpListener};
use std::thread;

use network::clock::Clock;
use serde_json::Value;

use super::*;

/// One end of a connection, and what its thread waits in.
struct Side {
    channel: Channel,
    poller: Poller,
}

impl Side {
    fn new(open: impl FnOnce(&Poller) -> io::Result<Channel>) -> Self {
        let poller = Poller::new(&Clock::system()).unwrap();
        let channel = open(&poller).unwrap();
        Self { channel, poller }
    }

    /// Send all that waits to be.
    fn flush(&mut self) {
        while !self.channel.flush(Instant::now()).unwrap() {
            self.poller.wait(self.channel.deadline()).unwrap();
        }
    }

    /// What the other end says next, waited for.
    fn next(&mut self) -> io::Result<Option<Message>> {
        loop {
            match self.channel.next(Instant::now())? {
                Came::Message(message) => return Ok(Some(message)),
                Came::Closed => return Ok(None),
                Came::Nothing => self.poller.wait(self.channel.deadline())?,
            }
        }
    }
}

/// Both ends of a connection: a client's, and a server's.
fn both() -> (Side, Side) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let client = thread::spawn(move || Side::new(|poller| Channel::connect(address, poller)));
    let (stream, _) = listener.accept().unwrap();
    let server = Side::new(|poller| Channel::accept(stream, poller));
    (client.join().unwrap(), server)
}

#[test]
fn messages_go_both_ways() {
    let (mut client, mut server) = both();
    assert_eq!(client.channel.next(Instant::now()).unwrap(), Came::Nothing);
    let request = Message::request(1, "service/do", Value::Null);
    client.channel.send(&request);
    client.flush();
    assert_eq!(server.next().unwrap(), Some(request));
    let answer = Message::complete(1, "Success", Value::Null);
    server.channel.send(&answer);
    server.flush();
    assert_eq!(client.next().unwrap(), Some(answer));
}

/// A message longer than the connection takes at once goes both ways, as
/// each end reads what it's sent, though it has more to send.
#[test]
fn a_message_of_any_length_comes_whole() {
    let (mut client, mut server) = both();
    let long = Message::request(1, "service/do", "long".repeat(1024 * 1024).into());
    client.channel.send(&long);
    let sending = thread::spawn(move || {
        client.flush();
        client
    });
    assert_eq!(server.next().unwrap(), Some(long));
    drop(sending.join().unwrap());
    assert_eq!(server.next().unwrap(), None);
}

/// One that takes nothing of a message for as long as it may is gone, and
/// nothing is read of it meanwhile.
#[test]
fn a_server_that_takes_nothing_is_given_up_on() {
    let (mut client, mut server) = both();
    let now = Instant::now();
    let long = Message::request(1, "service/do", "long".repeat(4 * 1024 * 1024).into());
    client.channel.send(&long);
    assert_eq!(client.channel.next(now).unwrap(), Came::Nothing);
    assert_eq!(client.channel.deadline(), Some(now + WRITE));
    server
        .channel
        .send(&Message::request(2, "service/do", Value::Null));
    server.flush();
    let almost = now + WRITE - Duration::from_millis(1);
    assert_eq!(client.channel.next(almost).unwrap(), Came::Nothing);
    let gone = client.channel.next(now + WRITE).unwrap_err();
    assert_eq!(gone.kind(), io::ErrorKind::TimedOut);
}

#[test]
fn a_ping_is_answered_and_what_isnt_a_message_let_be() {
    let (mut client, mut server) = both();
    server.channel.write(Outgoing::Ping(b"there?"));
    server.channel.write(Outgoing::Message(b"nonsense"));
    let after = Message::request(2, "service/do", Value::Null);
    server.channel.send(&after);
    server.flush();
    assert_eq!(client.next().unwrap(), Some(after));
    client.flush();
    let mut frames = [0; 12];
    let mut read = 0;
    while read < frames.len() {
        match server.channel.tcp.read(&mut frames[read..]) {
            Ok(n) => read += n,
            Err(_) => server.poller.wait(None).unwrap(),
        }
    }
    assert_eq!(frames[..2], [0x8a, 0x86], "a pong of as many bytes, masked");
}

#[test]
fn a_connection_closed_ends_its_reading_at_both_ends() {
    let (mut client, mut server) = both();
    server.channel.write(Outgoing::Close);
    server.flush();
    assert_eq!(client.next().unwrap(), None);
    assert_eq!(server.next().unwrap(), None, "it says so too");
    drop(server);
    let late = Message::complete(1, "Late", Value::Null);
    let ended = std::iter::repeat_with(|| {
        client.channel.send(&late);
        client.channel.flush(Instant::now())
    });
    // It takes a while to be known here.
    assert!(ended.into_iter().any(|sent| sent.is_err()));
}

#[test]
fn what_isnt_a_websocket_isnt_connected_to() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let web = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
        let mut request = Vec::new();
        let _ = stream.read_to_end(&mut request);
    });
    let poller = Poller::new(&Clock::system()).unwrap();
    assert!(Channel::connect(address, &poller).is_err());
    web.join().unwrap();
}
