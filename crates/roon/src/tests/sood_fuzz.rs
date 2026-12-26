use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::test]
fn any_datagram_is_read_or_left_without_panicking(tc: TestCase) {
    let mut datagram = Message::reply(&Server {
        id: "core".into(),
        name: "Den".into(),
        version: "2".into(),
        address: SocketAddr::from((Ipv4Addr::LOCALHOST, 1)),
    })
    .bytes();
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(4)) {
        let at = tc.draw(gs::integers::<usize>().max_value(datagram.len() - 1));
        datagram[at] = tc.draw(gs::integers::<u8>());
    }
    datagram.truncate(tc.draw(gs::integers::<usize>().max_value(datagram.len())));
    datagram.extend(tc.draw(gs::binary().max_size(16)));
    if let Some(message) = Message::parse(&datagram) {
        assert_eq!(Message::parse(&message.bytes()), Some(message.clone()));
        let _ = Server::answering(&message, Ipv4Addr::LOCALHOST.into());
    }
}
