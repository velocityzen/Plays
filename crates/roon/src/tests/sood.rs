use super::*;

const HERE: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 7));

fn server() -> Server {
    Server {
        id: "core-1".into(),
        name: "Den".into(),
        version: "2.0 (build 1)".into(),
        address: SocketAddr::new(HERE, 9330),
    }
}

/// A reply with `name` said to be `value`, or not said.
fn reply_with(name: &str, value: Option<&str>) -> Message {
    let mut reply = Message::reply(&server());
    reply.properties.retain(|(key, _)| key != name);
    if let Some(value) = value {
        let property = (name.to_owned(), Some(value.to_owned()));
        reply.properties.push(property);
    }
    reply
}

#[test]
fn a_query_is_written_as_servers_read_it() {
    let bytes = Message::query("t").bytes();
    let mut expected = b"SOOD\x02Q\x10query_service_id\x00\x24".to_vec();
    expected.extend(b"00720724-5143-4a9b-abac-0e50cba674bb");
    expected.extend(b"\x04_tid\x00\x01t");
    assert_eq!(bytes, expected);
    assert!(Message::parse(&bytes).unwrap().asks_for_servers());
}

#[test]
fn a_reply_says_which_server_it_is() {
    let reply = Message::reply(&server()).bytes();
    let read = Message::parse(&reply).unwrap();
    assert_eq!(Server::answering(&read, HERE), Some(server()));
    assert!(!read.asks_for_servers());
}

#[test]
fn a_server_is_reached_where_its_answer_came_from() {
    let mut reply = Message::reply(&server());
    let elsewhere = ("_replyaddr".to_owned(), Some("198.51.100.1".to_owned()));
    reply.properties.push(elsewhere);
    let found = Server::answering(&reply, HERE).unwrap();
    assert_eq!(found.address.ip(), HERE);
}

#[test]
fn what_isnt_a_servers_answer_is_no_server() {
    for (name, value) in [
        ("service_id", Some("another service")),
        ("service_id", None),
        ("unique_id", Some("")),
        ("unique_id", None),
        ("http_port", Some("nine")),
        ("http_port", Some("70000")),
        ("http_port", None),
    ] {
        let reply = reply_with(name, value);
        assert_eq!(Server::answering(&reply, HERE), None, "{name}: {value:?}");
    }
    assert_eq!(Server::answering(&Message::query("t"), HERE), None);
}

#[test]
fn a_server_that_gives_no_name_is_called_what_it_is() {
    for name in [None, Some(""), Some("\u{202e}\u{7}")] {
        let server = Server::answering(&reply_with("name", name), HERE);
        assert_eq!(server.unwrap().name, "Roon Server");
    }
}

#[test]
fn a_value_may_be_empty_or_none() {
    let read = Message::parse(b"SOOD\x02R\x01a\x00\x00\x01b\xff\xff").unwrap();
    assert_eq!(
        read.properties,
        [
            ("a".to_owned(), Some(String::new())),
            ("b".to_owned(), None)
        ]
    );
    assert_eq!(read.get("a"), Some(""));
    assert_eq!(read.get("b"), None);
}

#[test]
fn a_datagram_cut_short_isnt_read() {
    for bytes in [
        &b""[..],
        b"SOOD",
        b"SOOD\x02",
        b"SOOD\x01Q",
        b"SOOD\x02X",
        b"HTTP/1.1 200 OK",
        b"SOOD\x02R\x05ab",
        b"SOOD\x02R\x01a\x00",
        b"SOOD\x02R\x01a\x00\x05ab",
        b"SOOD\x02R\x00\x00\x00",
        b"SOOD\x02R\x01\xff\x00\x00",
    ] {
        assert_eq!(Message::parse(bytes), None, "{bytes:?}");
    }
}
