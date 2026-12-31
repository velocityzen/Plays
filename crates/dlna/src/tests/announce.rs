use std::net::Ipv6Addr;

use network::clock::Clock;

use super::*;
use crate::ssdp::{GROUP, MEDIA_RENDERER, kinds, search};
use crate::testing::{Kept, started, started_at, started_by};

/// Hears a group of the test's own, on this computer alone.
struct Neighbour {
    socket: UdpSocket,
    group: SocketAddrV4,
}

impl Neighbour {
    fn listening() -> Self {
        let socket = group_listener(Ipv4Addr::UNSPECIFIED.into(), 0).unwrap();
        socket
            .join_multicast_v4(GROUP.ip(), &Ipv4Addr::LOCALHOST)
            .unwrap();
        let port = socket.local_addr().unwrap().port();
        Self {
            socket,
            group: SocketAddrV4::new(*GROUP.ip(), port),
        }
    }

    /// The next `count` messages on `socket`, and where each came from.
    fn hear(socket: &UdpSocket, count: usize) -> Vec<(Message, SocketAddr)> {
        let mut buffer = [0; 4096];
        (0..count)
            .map(|_| {
                let (n, from) = socket.recv_from(&mut buffer).unwrap();
                (Message::parse(&buffer[..n]).expect("SSDP's"), from)
            })
            .collect()
    }
}

/// It says what it is on the network as it's announced, a second later
/// again, then thrice before that lapses, each time from where its
/// description is; and that it's gone, once it's let go of.
#[test]
fn it_says_it_is_here_till_it_is_gone() {
    let clock = Clock::stepped(Instant::now());
    let kept = Arc::new(Kept::default());
    let receiver = started_by(&kept, clock.clone());
    let near = Neighbour::listening();
    let announced = Announced::start(&receiver.serving, near.group).unwrap();
    let alive = |heard: Vec<(Message, SocketAddr)>| {
        let mut said = Vec::new();
        for (message, from) in heard {
            let Message::Alive(advert) = message else {
                panic!("{message:?}")
            };
            assert_eq!(from.ip(), IpAddr::from(Ipv4Addr::LOCALHOST));
            assert_eq!(advert.location, receiver.serving.site.location(from.ip()));
            assert_eq!(advert.udn, receiver.udn());
            assert_eq!(advert.max_age, kept.core().owner.max_age());
            said.push(advert.kind);
        }
        said
    };
    let all = kinds(receiver.udn());
    assert_eq!(alive(Neighbour::hear(&near.socket, all.len())), all);
    let mut at = Duration::ZERO;
    // Told again after a second, then every ten minutes of half an hour.
    for due in [1, 601, 1201] {
        while at < Duration::from_secs(due) {
            // The one waiting for its events, and the one telling.
            clock.until_waiting(2);
            clock.step(LOOK);
            at += LOOK;
        }
        assert_eq!(
            alive(Neighbour::hear(&near.socket, all.len())),
            all,
            "{due} s in"
        );
    }
    drop(announced);
    for ((message, _), kind) in Neighbour::hear(&near.socket, all.len()).iter().zip(&all) {
        let gone = Message::Byebye {
            udn: receiver.udn().into(),
            kind: (*kind).into(),
        };
        assert_eq!(*message, gone);
    }
}

/// Searched for on the network, it answers from where it's found, once
/// for each thing it is that's searched for, and nothing for what it
/// isn't.
#[test]
fn a_search_on_the_network_is_answered() {
    let kept = Arc::new(Kept::default());
    let receiver = started(&kept);
    let near = Neighbour::listening();
    let _announced = Announced::start(&receiver.serving, near.group).unwrap();
    // On the group once it's said it's here.
    Neighbour::hear(&near.socket, 1);
    let sender = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    SockRef::from(&sender)
        .set_multicast_if_v4(&Ipv4Addr::LOCALHOST)
        .unwrap();
    let ask = |target: &str| {
        let search = search(target, 1, near.group.into());
        sender.send_to(search.as_bytes(), near.group).unwrap();
    };
    ask("urn:schemas-upnp-org:device:MediaServer:1");
    ask(MEDIA_RENDERER);
    ask("ssdp:all");
    let mut answered = Vec::new();
    for (message, from) in Neighbour::hear(&sender, 7) {
        let Message::Alive(advert) = message else {
            panic!("{message:?}")
        };
        assert_eq!(advert.location, receiver.serving.site.location(from.ip()));
        answered.push(advert.kind);
    }
    let mut expected = vec![MEDIA_RENDERER];
    expected.extend(kinds(receiver.udn()));
    assert_eq!(answered, expected);
}

/// Each network is told as it comes, again a second later, then thrice
/// while what it's told holds; one that went and came back is told anew.
#[test]
fn a_network_is_told_as_it_comes_and_before_it_forgets() {
    let (home, vpn) = (Ipv4Addr::new(192, 0, 2, 7), Ipv4Addr::new(198, 51, 100, 7));
    let start = Instant::now();
    let after = |seconds: u64| start + Duration::from_secs(seconds);
    let max_age = Duration::from_secs(300);
    let mut told = Told::default();
    let mut due = |here: &[Ipv4Addr], seconds| told.due(here, after(seconds), max_age);
    assert_eq!(due(&[home], 0), [home]);
    assert!(due(&[home], 0).is_empty());
    assert_eq!(due(&[home, vpn], 1), [home, vpn]);
    assert_eq!(due(&[home, vpn], 2), [vpn], "a second time");
    assert!(due(&[home, vpn], 100).is_empty());
    assert_eq!(due(&[home, vpn], 101), [home]);
    assert!(due(&[], 102).is_empty());
    assert_eq!(due(&[home], 103), [home], "back again");
    assert!(due(&[home], 103).is_empty());
}

/// One at every address tells each network this computer is on, and one
/// at an address its own alone: none over IPv6, which has no group here.
#[test]
fn it_is_told_of_where_it_takes_senders() {
    let kept = Arc::new(Kept::default());
    let networks = |at: IpAddr| {
        let receiver = started_at(&kept, at, Clock::system());
        receiver.serving.site.networks()
    };
    assert_eq!(networks(Ipv4Addr::LOCALHOST.into()), [Ipv4Addr::LOCALHOST]);
    assert!(networks(Ipv6Addr::LOCALHOST.into()).is_empty());
    assert_eq!(networks(Ipv4Addr::UNSPECIFIED.into()), interfaces().v4);
}
