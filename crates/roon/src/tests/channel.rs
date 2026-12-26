use std::net::{Ipv4Addr, TcpListener};
use std::thread;

use serde_json::Value;

use super::*;

/// Both ends of a connection: a client's, and a server's.
fn both() -> ((Arc<Channel>, Reading), (Arc<Channel>, Reading)) {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    let client = thread::spawn(move || Channel::connect(address).unwrap());
    let server = Channel::accept(listener.accept().unwrap().0).unwrap();
    (client.join().unwrap(), server)
}

#[test]
fn messages_go_both_ways() {
    let ((client, mut to_client), (server, mut to_server)) = both();
    let request = Message::request(1, "service/do", Value::Null);
    client.send(&request).unwrap();
    assert_eq!(to_server.next().unwrap(), Some(request));
    let answer = Message::complete(1, "Success", Value::Null);
    server.send(&answer).unwrap();
    assert_eq!(to_client.next().unwrap(), Some(answer));
}

#[test]
fn a_ping_is_answered_and_what_isnt_a_message_let_be() {
    let ((_client, mut to_client), (server, _to_server)) = both();
    server.write(Outgoing::Ping(b"there?")).unwrap();
    server.write(Outgoing::Message(b"nonsense")).unwrap();
    let after = Message::request(2, "service/do", Value::Null);
    server.send(&after).unwrap();
    assert_eq!(to_client.next().unwrap(), Some(after));
    let mut answered = &server.stream;
    let mut frames = [0; 12];
    io::Read::read_exact(&mut answered, &mut frames).unwrap();
    assert_eq!(frames[..2], [0x8a, 0x86], "a pong of as many bytes, masked");
}

#[test]
fn a_connection_closed_ends_its_reading_at_both_ends() {
    let ((client, mut to_client), (server, mut to_server)) = both();
    server.write(Outgoing::Close).unwrap();
    assert_eq!(to_client.next().unwrap(), None);
    client.close();
    assert_eq!(to_server.next().unwrap(), None);
    assert!(
        client
            .send(&Message::complete(1, "Late", Value::Null))
            .is_err()
    );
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
        let _ = io::Read::read_to_end(&mut stream, &mut request);
    });
    assert!(Channel::connect(address).is_err());
    web.join().unwrap();
}
