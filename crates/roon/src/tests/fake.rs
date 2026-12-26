use std::io::Read as _;
use std::net::TcpStream;

use super::*;

#[test]
fn what_isnt_a_websocket_is_let_go_of() {
    let fake = FakeServer::start();
    let mut stream = TcpStream::connect(fake.server().address).unwrap();
    std::io::Write::write_all(&mut stream, b"GET / HTTP/1.1\r\n\r\n").unwrap();
    let mut said = Vec::new();
    let _ = stream.read_to_end(&mut said);
    assert!(said.is_empty());
    assert_eq!(fake.state().asked, []);
}
