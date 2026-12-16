use std::io::{Read, Write};
use std::net::TcpStream;

use super::*;

fn device(kind: Protocol, id: &str, name: &str, ip: [u8; 4]) -> Device {
    Device {
        kind,
        id: id.into(),
        name: name.into(),
        shows: Shows::Video,
        address: SocketAddr::from((ip, 1900)),
    }
}

#[test]
fn devices_of_a_protocol_sharing_a_name_are_told_apart_by_address() {
    let mut devices = vec![
        device(
            Protocol::Dlna,
            "uuid:tv",
            "Living Room TV",
            [192, 168, 1, 20],
        ),
        device(
            Protocol::Dlna,
            "uuid:other",
            "Living Room TV",
            [192, 168, 1, 66],
        ),
        device(Protocol::AirPlay, "tv", "Living Room TV", [192, 168, 1, 20]),
        device(Protocol::Dlna, "uuid:den", "Den", [192, 168, 1, 30]),
    ];
    told_apart(&mut devices);
    let names: Vec<&str> = devices.iter().map(|device| device.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "Living Room TV (192.168.1.20)",
            "Living Room TV (192.168.1.66)",
            "Living Room TV",
            "Den",
        ]
    );
}

/// Casting is set up with the app; the stream server listens only once a
/// cast needs it.
#[test]
fn the_stream_server_doesnt_listen_until_a_cast_needs_it() {
    assert_eq!(Casting::local(Vec::new()).server.listening(), []);
}

/// Work that waits goes on threads of its own where casting isn't set up
/// and as the app sets it up, and here as a test's is.
#[gpui::test]
fn work_that_waits_goes_as_casting_says(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        assert_eq!(Casting::spawner(cx), Spawner::Threads);
        cx.set_global(Casting::new(Vec::new()));
        assert_eq!(Casting::spawner(cx), Spawner::Threads);
        cx.set_global(Casting::local(Vec::new()));
        assert_eq!(Casting::spawner(cx), Spawner::Here);
    });
}

/// A target let go of says a change once it stops looking, for a test
/// waiting for it.
#[test]
fn a_target_let_go_of_says_a_change_once_it_stops() {
    use crate::testing::changes_here;

    let said = changes_here();
    let_go(Arc::new(fake::FakeTarget::default()), Spawner::Here);
    assert_eq!(changes_here(), said + 1);
}

/// What `url` serves: its status and body.
pub(super) fn get(url: &str) -> (u16, Vec<u8>) {
    let rest = url.strip_prefix("http://").expect("an http:// URL");
    let (host, path) = rest.split_once('/').expect("a path");
    let mut stream = TcpStream::connect(host).expect("the stream server");
    write!(
        stream,
        "GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).unwrap();
    let end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("a response head");
    let head = String::from_utf8_lossy(&response[..end]);
    let status = head.split(' ').nth(1).unwrap().parse().unwrap();
    (status, response[end + 4..].to_vec())
}
