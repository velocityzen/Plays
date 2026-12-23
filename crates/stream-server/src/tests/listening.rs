use std::io;
use std::net::{TcpListener, TcpStream};

use super::*;
use crate::http::Response;
use crate::testing::nothing_listens_at;

#[cfg(target_os = "macos")]
#[path = "listening+macos.rs"]
mod macos;

/// Listening at `at`, answering nothing.
fn start(at: SocketAddr) -> Result<Listening, Error> {
    listen(at, Arc::new(|_| Response::status(404)), |_| true)
}

fn here(ip: impl Into<IpAddr>) -> SocketAddr {
    SocketAddr::new(ip.into(), 0)
}

fn listened(at: SocketAddr) -> bool {
    TcpStream::connect(at).is_ok()
}

/// Where a device reaches this computer: over its IP version, at the
/// address a packet to it goes out from.
#[test]
fn the_way_back_from_a_device() {
    let any_v6 = here(Ipv6Addr::UNSPECIFIED);
    let any_v4 = here(Ipv4Addr::UNSPECIFIED);
    let at = |text: &str| text.parse::<SocketAddr>().unwrap();
    assert_eq!(
        local_address(at("[::1]:8009"), any_v6).unwrap(),
        here(Ipv6Addr::LOCALHOST)
    );
    assert_eq!(
        local_address(at("127.0.0.1:8009"), any_v6).unwrap(),
        here(Ipv4Addr::LOCALHOST)
    );
    assert!(matches!(
        local_address(at("[::1]:8009"), any_v4),
        Err(Error::Unsupported(_))
    ));
}

/// Each address is listened at on a port of its own, which its casts'
/// URLs have, once and for all while it's listened at.
#[test]
fn each_address_is_listened_at_on_a_port_of_its_own() {
    let mut places = Places::default();
    let ipv4 = here(Ipv4Addr::LOCALHOST);
    let ipv6 = here(Ipv6Addr::LOCALHOST);
    let at_ipv4 = places.port(ipv4);
    let at_ipv6 = places.port(ipv6);
    assert_eq!(at_ipv4.load(Ordering::Relaxed), 0, "till it's listened at");
    assert!(places.listening().is_empty());

    places.listen(ipv4, &at_ipv4, start).unwrap();
    places.listen(ipv6, &at_ipv6, start).unwrap();
    let ports = [&at_ipv4, &at_ipv6].map(|port| port.load(Ordering::Relaxed));
    assert_eq!(
        places.listening(),
        [
            SocketAddr::new(ipv4.ip(), ports[0]),
            SocketAddr::new(ipv6.ip(), ports[1])
        ]
    );
    assert!(Arc::ptr_eq(&places.port(ipv4), &at_ipv4), "the one port");
    places
        .listen(ipv4, &at_ipv4, |_| panic!("listened at again"))
        .unwrap();
    assert!(listened(places.listening()[0]));
}

/// Where no cast is served anymore it's no longer listened at, its port
/// kept for those there; where there's none, it's forgotten.
#[test]
fn listening_stops_where_no_cast_is_served() {
    let mut places = Places::default();
    let ipv4 = here(Ipv4Addr::LOCALHOST);
    let ipv6 = here(Ipv6Addr::LOCALHOST);
    let at_ipv4 = places.port(ipv4);
    let at_ipv6 = places.port(ipv6);
    places.listen(ipv4, &at_ipv4, start).unwrap();
    places.listen(ipv6, &at_ipv6, start).unwrap();
    let [listening_ipv4, listening_ipv6] = places.listening()[..] else {
        panic!();
    };
    let cast = |at, served, device| Kept { at, served, device };
    let device = IpAddr::from(Ipv4Addr::LOCALHOST);

    places.settle(&[
        cast(ipv4, true, device),
        cast(ipv6, false, Ipv6Addr::LOCALHOST.into()),
    ]);
    assert_eq!(places.listening(), [listening_ipv4], "where one's served");
    assert!(nothing_listens_at(listening_ipv6));
    assert!(Arc::ptr_eq(&places.port(ipv6), &at_ipv6), "kept for it");

    places.settle(&[cast(ipv4, true, device)]);
    assert!(!Arc::ptr_eq(&places.port(ipv6), &at_ipv6), "forgotten");
    assert_eq!(places.listening(), [listening_ipv4]);

    places.settle(&[]);
    assert_eq!(places.listening(), []);
    assert!(nothing_listens_at(listening_ipv4));
}

/// An address that isn't this computer's can't be listened at: said so,
/// nothing listened.
#[test]
fn an_address_not_this_computers_isnt_listened_at() {
    let mut places = Places::default();
    // TEST-NET-1, no computer's.
    let elsewhere = here(Ipv4Addr::new(192, 0, 2, 1));
    let port = places.port(elsewhere);
    assert!(matches!(
        places.listen(elsewhere, &port, start),
        Err(Error::Io(_))
    ));
    assert_eq!(port.load(Ordering::Relaxed), 0);
    assert!(places.listening().is_empty());
}

/// Where a cast is served, what's open from a device cast to elsewhere
/// closes, as does all that's open where none is.
#[test]
fn a_place_lets_go_of_devices_cast_to_elsewhere() {
    let mut places = Places::default();
    let first = here(Ipv4Addr::LOCALHOST);
    // Another place this computer reaches itself at, on a port of its own.
    let second = TcpListener::bind(first).unwrap().local_addr().unwrap();
    let ports = [first, second].map(|at| {
        let port = places.port(at);
        places.listen(at, &port, start).unwrap();
        port.load(Ordering::Relaxed)
    });
    let open = |port| TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    let mut at_first = open(ports[0]);
    let mut at_second = open(ports[1]);
    // Taken by each listener.
    for at in [first, second] {
        let listening = places.0[&at].listening.as_ref().unwrap();
        listening.connections().wait_for(1);
    }
    let this = IpAddr::from(Ipv4Addr::LOCALHOST);
    let elsewhere = IpAddr::from(Ipv4Addr::new(192, 0, 2, 1));
    places.settle(&[
        Kept {
            at: first,
            served: true,
            device: elsewhere,
        },
        Kept {
            at: second,
            served: true,
            device: this,
        },
    ]);
    // Asked, it doesn't answer, where one still open would at once.
    let closed = |open: &mut TcpStream| {
        if std::io::Write::write_all(open, b"HEAD / HTTP/1.1\r\n\r\n").is_err() {
            return true;
        }
        let read = std::io::Read::read(open, &mut [0; 1]);
        matches!(read, Ok(0))
            || read.is_err_and(|err| {
                matches!(
                    err.kind(),
                    io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe
                )
            })
    };
    assert!(closed(&mut at_first), "cast to elsewhere there");
    // Open, with nothing to read yet.
    at_second.set_nonblocking(true).unwrap();
    let kept = std::io::Read::read(&mut at_second, &mut [0; 1]);
    assert!(
        kept.is_err_and(|err| err.kind() == io::ErrorKind::WouldBlock),
        "its own"
    );
}
