use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::Ipv4Addr;
use std::sync::mpsc;

use super::*;

const LIMITS: Limits = Limits {
    all: 6,
    from_one: 2,
};

/// This computer, at a port the system picks.
fn here() -> SocketAddr {
    (Ipv4Addr::LOCALHOST, 0).into()
}

/// A server here that says back each byte it's sent, letting in those
/// `admit` does.
fn echoing(admit: impl Fn(IpAddr) -> bool + Send + 'static) -> Listening {
    let timed = (Connections::new(LIMITS), Clock::system());
    let echo = |taken: Taken| {
        let mut stream: &TcpStream = &taken.stream;
        let mut byte = [0];
        while stream.read_exact(&mut byte).is_ok() && stream.write_all(&byte).is_ok() {}
    };
    Listening::start(here(), "echo", timed, admit, echo).unwrap()
}

/// Whether what's sent on `stream` is said back, rather than it closed.
fn echoed(stream: &mut TcpStream) -> bool {
    let mut back = [0];
    stream.write_all(b"a").is_ok() && stream.read_exact(&mut back).is_ok() && back == *b"a"
}

/// A connection to `listener`, and the listener's end of it.
fn connected(listener: &TcpListener) -> (TcpStream, TcpStream) {
    let ours = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    (ours, listener.accept().unwrap().0)
}

/// One device holding as many connections as it may keeps no other out,
/// though all of them together are capped; a place a device gave back is
/// taken again, by it or another.
#[test]
fn one_device_takes_no_more_than_its_share_of_the_connections() {
    let listener = TcpListener::bind(here()).unwrap();
    let connections = Connections::<()>::new(LIMITS);
    let device = |n: usize| IpAddr::from([192, 0, 2, n as u8]);
    let mut held = Vec::new();
    let mut take = |from| {
        let (ours, theirs) = connected(&listener);
        let place = connections.place(&theirs, from);
        held.push(ours);
        place
    };
    let greedy: Vec<_> = (0..LIMITS.from_one).map(|_| take(device(1))).collect();
    assert!(greedy.iter().all(Option::is_some));
    assert!(take(device(1)).is_none(), "past its share");
    let others: Vec<_> = (LIMITS.from_one..LIMITS.all)
        .map(|n| take(device(n)))
        .collect();
    assert!(others.iter().all(Option::is_some), "the others taken");
    assert_eq!(connections.open().len(), LIMITS.all);
    assert!(take(device(99)).is_none(), "past them all");
    drop(others);
    assert!(take(device(99)).is_some(), "a place given back");
    assert!(take(device(1)).is_none(), "still past its share");
    drop(greedy);
    assert!(take(device(1)).is_some(), "its own given back");
}

/// What's past the most from one device is closed as it comes, and one of
/// its own closing makes room for another.
#[test]
fn connections_past_the_most_at_once_are_closed() {
    let server = echoing(|_| true);
    let connect = || TcpStream::connect(server.address()).unwrap();
    let mut open: Vec<_> = (0..LIMITS.from_one).map(|_| connect()).collect();
    assert!(open.iter_mut().all(echoed));
    assert!(!echoed(&mut connect()), "one too many");
    drop(open);
    server.connections().wait_for(0);
    assert!(echoed(&mut connect()));
}

/// One not let in is closed before it takes a place.
#[test]
fn a_device_not_let_in_is_closed() {
    let (asked, asking) = mpsc::channel();
    let server = echoing(move |from| {
        asked.send(from).unwrap();
        false
    });
    let mut out = TcpStream::connect(server.address()).unwrap();
    assert!(!echoed(&mut out));
    assert_eq!(asking.recv().unwrap(), Ipv4Addr::LOCALHOST);
    assert!(server.connections().open().is_empty());
}

/// Those from a device no longer served are closed, the others kept.
#[test]
fn connections_of_a_device_no_longer_served_are_closed() {
    let server = echoing(|_| true);
    let mut open = TcpStream::connect(server.address()).unwrap();
    assert!(echoed(&mut open));
    server
        .connections()
        .close_unless(|from| from == Ipv4Addr::LOCALHOST);
    assert!(echoed(&mut open), "its own kept");
    server.connections().close_unless(|_| false);
    assert!(!echoed(&mut open));
    server.connections().wait_for(0);
}

/// Dropped, it stops at once, with no connection to wake it: those open
/// close, and none is taken after.
#[test]
fn a_server_dropped_stops_at_once() {
    let server = echoing(|_| true);
    let (address, connections) = (server.address(), Arc::clone(server.connections()));
    let mut open = TcpStream::connect(address).unwrap();
    assert!(echoed(&mut open));
    drop(server);
    assert!(!echoed(&mut open), "still open");
    connections.wait_for(0);
    assert!(TcpStream::connect(address).is_err(), "still listening");
}

/// Told to stop, one that takes connections itself has no more, though
/// one waits to be taken.
#[test]
fn a_listener_told_to_stop_takes_no_more() {
    let (mut listener, stopper) = Listener::new(TcpListener::bind(here()).unwrap()).unwrap();
    let address = listener.listener.local_addr().unwrap();
    let first = TcpStream::connect(address).unwrap();
    let (taken, from) = listener.take().unwrap();
    assert_eq!(taken.peer_addr().unwrap(), first.local_addr().unwrap());
    assert_eq!(from, Ipv4Addr::LOCALHOST);
    let _waiting = TcpStream::connect(address).unwrap();
    assert!(stopper.stop());
    assert!(listener.take().is_none());
}

/// Where taking one fails, as it does out of file descriptors, it waits a
/// while and takes the next; where there's none to take, till one comes.
#[test]
fn after_a_connection_that_cannot_be_taken_it_waits_and_takes_the_next() {
    let listener = TcpListener::bind(here()).unwrap();
    let (ours, theirs) = connected(&listener);
    let mut given = vec![
        Ok(theirs),
        Err(io::ErrorKind::WouldBlock.into()),
        Err(io::ErrorKind::Interrupted.into()),
        Err(io::Error::other("out of files")),
        Err(io::Error::other("out of files")),
    ];
    let slept = RefCell::new(Vec::new());
    let sleep = |most| slept.borrow_mut().push(most);
    let taken = take(|| given.pop().unwrap(), sleep, &Stop::default());
    assert_eq!(
        taken.unwrap().peer_addr().unwrap(),
        ours.local_addr().unwrap()
    );
    assert_eq!(
        *slept.borrow(),
        [Some(TAKE_AGAIN), Some(TAKE_AGAIN), None],
        "not again at once"
    );
}

/// Told to stop while it waits, it takes no more.
#[test]
fn a_listener_told_to_stop_as_it_waits_takes_no_more() {
    let stop = Stop::default();
    let accept = || Err::<TcpStream, _>(io::ErrorKind::WouldBlock.into());
    assert!(take(accept, |_| stop.stop(), &stop).is_none());
}

/// Each packet comes whole, with where it's from, though it's empty; what
/// doesn't fit is lost, and the next comes as it is.
#[test]
fn each_packet_is_taken_with_where_it_is_from() {
    let socket = UdpSocket::bind(here()).unwrap();
    let at = socket.local_addr().unwrap();
    let (mut packets, _stopper) = Packets::new(socket).unwrap();
    let ours = UdpSocket::bind(here()).unwrap();
    let from = ours.local_addr().unwrap();
    let mut buffer = [0; 4];
    for (sent, came) in [("one", "one"), ("", ""), ("longer", "long"), ("two", "two")] {
        ours.send_to(sent.as_bytes(), at).unwrap();
        assert_eq!(packets.take(&mut buffer), Some((came.len(), from)));
        assert_eq!(&buffer[..came.len()], came.as_bytes());
    }
}

/// With nothing to take, neither socket holds up its thread, which then
/// waits where it can be woken.
#[test]
fn a_socket_with_nothing_to_take_does_not_block() {
    let nothing = |err: io::Error| assert_eq!(err.kind(), io::ErrorKind::WouldBlock);
    let socket = UdpSocket::bind(here()).unwrap();
    let other = socket.try_clone().unwrap();
    let _packets = Packets::new(socket).unwrap();
    nothing(other.recv_from(&mut [0; 4]).unwrap_err());
    let socket = TcpListener::bind(here()).unwrap();
    let other = socket.try_clone().unwrap();
    let _listener = Listener::new(socket).unwrap();
    nothing(other.accept().unwrap_err());
}

/// Told to stop, a thread that waits for a packet wakes, with nothing sent
/// to it; and one that came isn't taken.
#[test]
fn a_wait_for_a_packet_is_woken_to_stop() {
    let bound = || UdpSocket::bind(here()).unwrap();
    let (mut packets, stopper) = Packets::new(bound()).unwrap();
    let waiting = thread::spawn(move || packets.take(&mut [0; 4]));
    assert!(stopper.stop());
    assert_eq!(waiting.join().unwrap(), None);

    let socket = bound();
    let at = socket.local_addr().unwrap();
    let (mut packets, stopper) = Packets::new(socket).unwrap();
    bound().send_to(b"late", at).unwrap();
    assert!(stopper.stop());
    assert_eq!(packets.take(&mut [0; 4]), None);
}
