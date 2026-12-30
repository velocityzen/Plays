use std::io::Write;
use std::net::{Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};
use std::thread;
use std::time::Instant;

use network::clock::Clock;

use super::*;
use crate::profile::AudioCodec;
use crate::testing::nothing_listens_at;

#[cfg(target_os = "macos")]
#[path = "server+macos.rs"]
mod macos;

/// The clip.
fn fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip.mp4")
}

/// A cast of the clip to a device that takes an MPEG-TS stream.
fn streamed(server: &Server) -> Cast {
    let clip = fixture();
    let profile = Profile {
        files: Vec::new(),
        hls: None,
        stream: true,
        ..Profile::default()
    };
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    server
        .add(CastRequest::new(Source::File(clip), profile), here)
        .unwrap()
}

/// The port the server listens on, at the one address it does.
fn port_of(server: &Server) -> Option<u16> {
    let listening = server.listening();
    assert!(listening.len() <= 1, "{listening:?}");
    listening.first().map(SocketAddr::port)
}

/// Whether something listens at `port` on this computer.
fn listened_at(port: u16) -> bool {
    TcpStream::connect(local(port)).is_ok()
}

/// `port` on this computer.
fn local(port: u16) -> SocketAddr {
    (Ipv4Addr::LOCALHOST, port).into()
}

/// The clip's subtitles, from their file.
fn srt() -> SubtitleSource {
    SubtitleSource::File {
        path: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip.srt"),
        stream: 0,
        encoding: None,
        class: None,
    }
}

/// Whether `cast` is served at `at`: not where nothing listens, nor
/// where another server does, as another test's may. That has nothing at
/// the cast's address, or answers whatever it's asked, at an address
/// nothing's at too.
fn serves_at(at: SocketAddr, cast: &Cast) -> bool {
    let has = |path: &str| {
        let Ok(mut open) = TcpStream::connect(at) else {
            return false;
        };
        write!(open, "HEAD {path} HTTP/1.1\r\nConnection: close\r\n\r\n").unwrap();
        let mut status = [0; 12];
        open.read_exact(&mut status).is_ok() && status == *b"HTTP/1.1 200"
    };
    let url = cast.url();
    let path = url.split_once("://").unwrap().1;
    has(&path[path.find('/').unwrap()..]) && !has("/no-cast/media")
}

/// Another server listening at `at`, if it's free, answering all it's
/// asked with `status`: where it listens.
fn another_at(at: SocketAddr, status: &'static str) -> Option<SocketAddr> {
    let other = TcpListener::bind(at).ok()?;
    let at = other.local_addr().unwrap();
    thread::spawn(move || {
        for open in other.incoming() {
            let answered = open.and_then(|mut open| {
                let mut asked = Vec::new();
                while !asked.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    open.read_exact(&mut byte)?;
                    asked.push(byte[0]);
                }
                write!(open, "HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n")
            });
            answered.ok();
        }
    });
    Some(at)
}

/// A connection to `port` at `at` that asked for what's at `url`, kept
/// open for the next request.
fn kept_open(at: IpAddr, port: u16, url: &str) -> TcpStream {
    let mut open = TcpStream::connect((at, port)).unwrap();
    let path = url.split_once(&format!(":{port}")).unwrap().1;
    write!(open, "HEAD {path} HTTP/1.1\r\n\r\n").unwrap();
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        open.read_exact(&mut byte).unwrap();
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).unwrap();
    assert!(head.starts_with("HTTP/1.1 200"), "{head}");
    assert!(head.contains("\r\nConnection: keep-alive\r\n"), "{head}");
    open
}

/// Whether `open` is closed, not left to wait out the time a kept-open
/// connection waits: asked again, it doesn't answer, where one still
/// open would at once.
fn closed_at_once(mut open: TcpStream) -> bool {
    if write!(open, "HEAD / HTTP/1.1\r\n\r\n").is_err() {
        return true;
    }
    let read = open.read(&mut [0; 16]);
    read.as_ref().map_or_else(
        |err| {
            matches!(
                err.kind(),
                io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe
            )
        },
        |read| *read == 0,
    )
}

/// A server given an opener opens each cast's source with it, FFmpeg
/// never: to plan the cast, and again as a job makes its segments.
#[test]
fn a_server_given_an_opener_opens_each_read_of_a_cast_with_it() {
    let (opener, opened) = crate::tests::noting(None);
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0)
        .with_openers(move || opener.clone());
    let clip = crate::tests::fixture("clip.mp4");
    let profile = crate::tests::hls(Segments::Fmp4);
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let cast = server
        .add(CastRequest::new(Source::File(clip.clone()), profile), here)
        .unwrap();
    let clip = clip.display().to_string();
    assert_eq!(*lock(&opened), [(clip.clone(), false)], "to plan it");
    let (video, _) = crate::tests::fetch(&cast.url(), Segments::Fmp4, 0);
    assert!(!video.times.is_empty());
    let opened = lock(&opened).clone();
    assert!(opened.len() > 1, "as its segment is made: {opened:?}");
    assert!(
        opened.iter().all(|read| *read == (clip.clone(), false)),
        "{opened:?}"
    );
    server.remove(&cast);
}

/// What an opener says of a source it can't open is what the cast says,
/// and a cast called off has it told to stop at once.
#[test]
fn a_source_its_opener_cannot_open_is_not_cast() {
    let (opener, opened) = crate::tests::noting(Some("refused"));
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0)
        .with_openers(move || opener.clone());
    let clip = crate::tests::fixture("clip.mp4");
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let request = || CastRequest::new(Source::File(clip.clone()), Profile::default());
    let refused = server.add(request(), here).map(|cast| cast.url());
    let said = format!("can't open {}: refused", clip.display());
    assert!(
        matches!(&refused, Err(Error::Source(why)) if *why == said),
        "{refused:?}"
    );
    assert_eq!(port_of(&server), None, "nothing to serve");

    let called_off = Arc::new(AtomicBool::new(true));
    let refused = server.add_cancellable(request(), here, &called_off);
    assert!(refused.is_err());
    let told: Vec<bool> = lock(&opened).iter().map(|(_, stop)| *stop).collect();
    assert_eq!(told, [false, true]);
}

/// The server listens from the first cast with a URL of it, on one port,
/// until the last is gone, and again for the next.
#[test]
fn listens_only_while_a_cast_is_served_from_it() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    assert_eq!(port_of(&server), None, "before a cast");
    // Served over IPv4, it can't be to a device over IPv6.
    let unreachable = server.add(
        CastRequest::new(Source::File(fixture()), Profile::default()),
        SocketAddr::from((Ipv6Addr::LOCALHOST, 0)),
    );
    assert!(matches!(unreachable, Err(Error::Unsupported(_))));
    assert_eq!(port_of(&server), None, "for a cast it can't serve");
    let first = streamed(&server);
    let port = port_of(&server).expect("listening for it");
    assert!(first.url().contains(&format!(":{port}/")), "{first:?}");
    let second = server
        .add(
            CastRequest::new(Source::File(fixture()), Profile::default()),
            SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        )
        .unwrap();
    assert_eq!(port_of(&server), Some(port), "on the one port");

    server.remove(&first);
    assert_eq!(port_of(&server), Some(port), "while the second is served");
    assert!(listened_at(port));
    let open = kept_open(Ipv4Addr::LOCALHOST.into(), port, &second.url());
    server.remove(&second);
    assert_eq!(port_of(&server), None, "once none is");
    assert!(nothing_listens_at(local(port)), "still listening");
    assert!(closed_at_once(open), "a connection kept open");

    let again = streamed(&server);
    let port = port_of(&server).expect("listening again");
    assert!(again.url().contains(&format!(":{port}/")), "{again:?}");
    drop(server);
    assert!(nothing_listens_at(local(port)), "listening once dropped");
}

/// Media a device fetches itself isn't listened for: subtitles served
/// beside it are, while it has them.
#[test]
fn a_cast_the_device_fetches_itself_is_listened_for_only_for_its_subtitles() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let source = Source::Stream {
        url: crate::tests::streamed("clip.mp4"),
        live: false,
    };
    let request = CastRequest::new(source, Profile::default());
    let cast = server.add(request.clone(), here).unwrap();
    assert_eq!(cast.plan().delivery, Delivery::Direct);
    assert_eq!(port_of(&server), None, "with no subtitles");
    assert_eq!(cast.state.told.port(), 0, "listened for");

    server.set_subtitles(&cast, Some(srt())).unwrap();
    let port = port_of(&server).expect("listening for its subtitles");
    let subtitles = cast.webvtt_url().unwrap();
    assert!(subtitles.contains(&format!(":{port}/")), "{subtitles}");
    assert_eq!(crate::tests::get(&subtitles).status, 200);
    server.set_subtitles(&cast, None).unwrap();
    assert_eq!(port_of(&server), None, "their subtitles off");

    let with = CastRequest {
        subtitles: Some(srt()),
        ..request
    };
    let with = server.add(with, here).unwrap();
    assert!(port_of(&server).is_some(), "asked with subtitles");
    server.remove(&with);
    assert_eq!(port_of(&server), None);

    // Its sound alone, with subtitles that go only into a picture.
    let sound = Source::Stream {
        url: crate::tests::streamed("tune.flac"),
        live: false,
    };
    let speaker = Profile {
        files: vec![Container::Flac],
        audio: vec![AudioCodec::Flac],
        ..Profile::default()
    };
    let forced = CastRequest {
        subtitles: Some(SubtitleSource::Forced(0)),
        ..CastRequest::new(sound, speaker)
    };
    let forced = server.add(forced, here).unwrap();
    assert_eq!(forced.plan().delivery, Delivery::Direct);
    assert_eq!(port_of(&server), None, "with subtitles not served");
}

/// A stream asked for with a user name and password goes to a device
/// that fetches streams itself through the server, so the device, and
/// anyone listening on the LAN, never gets the password; one without goes
/// to the device as it is.
#[test]
fn a_stream_with_a_password_is_cast_through_the_server_and_one_without_as_it_is() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let cast = |url: &str| {
        let source = Source::Stream {
            url: url.to_owned(),
            live: false,
        };
        server
            .add(CastRequest::new(source, Profile::default()), here)
            .unwrap()
    };
    let url = crate::tests::streamed("clip.mp4");
    let direct = cast(&url);
    assert_eq!(direct.plan().delivery, Delivery::Direct);
    assert_eq!(direct.url(), url);

    let with = cast(&url.replacen("://", "://viewer:secret@", 1));
    assert_ne!(with.plan().delivery, Delivery::Direct);
    let told = with.url();
    let port = port_of(&server).expect("served");
    assert!(told.contains(&format!(":{port}/")), "{told}");
    assert!(
        !told.contains("secret") && !told.contains("viewer"),
        "{told}"
    );
}

/// A player of its own, as another Plays is, is told a stream's own URL,
/// a user and password in it too, as it fetches the stream itself: the
/// URL reaches it over the connection that pairing encrypts.
#[test]
fn a_player_is_told_a_streams_own_url_with_its_user_and_password() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let url = crate::tests::streamed("clip.mp4").replacen("://", "://viewer:secret@", 1);
    let source = Source::Stream {
        url: url.clone(),
        live: false,
    };
    let cast = server
        .add(CastRequest::new(source, Profile::player()), here)
        .unwrap();
    assert_eq!(cast.plan().delivery, Delivery::Direct);
    assert_eq!(cast.url(), url);
}

/// A device no cast is for anymore is let go of: what's open from it
/// closes at once, while another device's cast is served there.
#[test]
fn a_device_no_longer_cast_to_is_let_go_of() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let to = |device: [u8; 4]| {
        server
            .add(
                CastRequest::new(Source::File(fixture()), Profile::default()),
                SocketAddr::from((device, 0)),
            )
            .unwrap()
    };
    let here = to([127, 0, 0, 1]);
    let other = to([127, 0, 0, 2]);
    let port = port_of(&server).unwrap();
    let open = kept_open(Ipv4Addr::LOCALHOST.into(), port, &here.url());
    server.remove(&here);
    assert!(closed_at_once(open));
    assert_eq!(port_of(&server), Some(port), "for the other device");
    server.remove(&other);
}

/// Where another server listens, a cast isn't served, whether that has
/// nothing at the cast's address or answers whatever it's asked.
#[test]
fn another_server_is_not_the_one_a_cast_is_served_by() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let [at] = server.listening()[..] else {
        panic!("{:?}", server.listening());
    };
    assert!(serves_at(at, &cast));
    for status in ["404 Not Found", "200 OK"] {
        let another = another_at(local(0), status).unwrap();
        assert!(!serves_at(another, &cast), "{status}");
    }
}

/// Cast to devices reaching this computer at two addresses, the server
/// listens at each, on a port of its own, and nowhere else: not at the
/// other's port, nor at every address. Where none is cast to anymore,
/// it's no longer listened at, what's open there closing.
#[test]
fn listens_where_each_device_reaches_it_alone() {
    let server = Server::segmented((Ipv6Addr::UNSPECIFIED, 0).into(), 1.0);
    let ipv4 = streamed(&server);
    let ipv6 = server
        .add(
            CastRequest::new(Source::File(fixture()), Profile::default()),
            SocketAddr::from((Ipv6Addr::LOCALHOST, 0)),
        )
        .unwrap();
    let listening = server.listening();
    let [at_ipv4, at_ipv6] = listening[..] else {
        panic!("{listening:?}");
    };
    assert_eq!(at_ipv4.ip(), IpAddr::from(Ipv4Addr::LOCALHOST));
    assert_eq!(at_ipv6.ip(), IpAddr::from(Ipv6Addr::LOCALHOST));
    assert!(ipv4.url().contains(&format!("/{at_ipv4}/")), "{ipv4:?}");
    assert!(ipv6.url().contains(&format!("/{at_ipv6}/")), "{ipv6:?}");
    assert!(serves_at(at_ipv4, &ipv4) && serves_at(at_ipv6, &ipv6));
    // Not at the other address at that port, where another server may
    // be, if each port isn't the other's.
    let elsewhere = [
        (
            SocketAddr::from((Ipv6Addr::LOCALHOST, at_ipv4.port())),
            &ipv6,
        ),
        (
            SocketAddr::from((Ipv4Addr::LOCALHOST, at_ipv6.port())),
            &ipv4,
        ),
    ];
    if at_ipv4.port() != at_ipv6.port() {
        for (at, cast) in elsewhere {
            assert!(!serves_at(at, cast), "{at}");
            another_at(at, "404 Not Found");
            assert!(!serves_at(at, cast), "{at}, another server there");
        }
    }
    let open = kept_open(at_ipv6.ip(), at_ipv6.port(), &ipv6.url());
    server.remove(&ipv6);
    assert_eq!(server.listening(), [at_ipv4], "for the other device");
    assert!(closed_at_once(open));
    assert!(nothing_listens_at(at_ipv6));
    server.remove(&ipv4);
    assert_eq!(server.listening(), []);
}

/// This computer's address on a network the tests can listen on, if it
/// has one; skipped, saying why, if not.
fn network_address() -> Option<IpAddr> {
    let Some(address) = if_addrs::get_if_addrs()
        .unwrap()
        .into_iter()
        .find(|interface| !interface.is_loopback() && interface.ip().is_ipv4())
        .map(|interface| interface.ip())
    else {
        test_skipped::skip(
            test_skipped::Need::Network,
            "no address but this computer's own",
        );
        return None;
    };
    // Where this computer doesn't let the tests on the local network, as
    // macOS may not, there's no listening there.
    if let Err(err) = TcpListener::bind((address, 0)) {
        test_skipped::skip(
            test_skipped::Need::Network,
            &format!("can't listen at {address}: {err}"),
        );
        return None;
    }
    Some(address)
}

/// A server, and its cast of the clip to a device at `address`.
fn cast_to(address: IpAddr) -> (Server, Cast) {
    let server = Server::segmented((Ipv6Addr::UNSPECIFIED, 0).into(), 1.0);
    let cast = server
        .add(
            CastRequest::new(Source::File(fixture()), Profile::default()),
            SocketAddr::new(address, 0),
        )
        .unwrap();
    (server, cast)
}

/// That `server` listens for `cast`, to a device at `address`, there
/// alone: its one listener is bound to `address`, as the system says. So
/// it takes connections to that address alone, none to this computer's
/// own (loopback), where something else may listen at the same port.
fn listened_at_alone(server: &Server, cast: &Cast, address: IpAddr) {
    let listening = server.listening();
    let [at] = listening[..] else {
        panic!("{listening:?}");
    };
    assert_eq!(at.ip(), address);
    assert!(cast.url().contains(&format!("/{at}/")), "{cast:?}");
    assert!(TcpStream::connect(at).is_ok());
}

/// Cast to a device on a network, the server listens at this computer's
/// address there alone, not at its own (loopback), nor any other.
#[test]
fn a_device_on_a_network_is_listened_for_at_the_address_it_reaches() {
    let Some(address) = network_address() else {
        return;
    };
    let (server, cast) = cast_to(address);
    listened_at_alone(&server, &cast, address);
    server.remove(&cast);
}

/// A server at an address of its own is listened to there, and its URLs say
/// so, though the device is reached from another address of this computer,
/// as where it's on two networks.
#[test]
fn a_server_at_an_address_of_its_own_says_that_one_to_every_device() {
    let Some(network) = network_address() else {
        return;
    };
    let loopback = IpAddr::from(Ipv4Addr::LOCALHOST);
    for (own, device) in [(network, loopback), (loopback, network), (network, network)] {
        let server = Server::segmented((own, 0).into(), 1.0);
        let cast = server
            .add(
                CastRequest::new(Source::File(fixture()), Profile::default()),
                SocketAddr::new(device, 0),
            )
            .unwrap();
        listened_at_alone(&server, &cast, own);
        server.remove(&cast);
    }
}

/// Something else listening at this computer's own address (loopback), at
/// the port the server took on a network, as another program may, isn't
/// taken for the server.
#[test]
fn another_listening_at_loopback_at_the_port_taken_on_a_network_isnt_the_server() {
    let Some(address) = network_address() else {
        return;
    };
    let (server, cast) = cast_to(address);
    let port = port_of(&server).unwrap();
    let _other = TcpListener::bind(local(port));
    assert!(listened_at(port), "nothing at {}", local(port));
    listened_at_alone(&server, &cast, address);
    server.remove(&cast);
}

/// Served over IPv4 alone, wherever a device reaches it, a device over
/// IPv6 isn't cast to, nor listened for.
#[test]
fn served_over_ipv4_no_device_over_ipv6_is_listened_for() {
    let server = Server::segmented((Ipv4Addr::UNSPECIFIED, 0).into(), 1.0);
    let unreachable = server.add(
        CastRequest::new(Source::File(fixture()), Profile::default()),
        SocketAddr::from((Ipv6Addr::LOCALHOST, 0)),
    );
    assert!(matches!(unreachable, Err(Error::Unsupported(_))));
    assert_eq!(server.listening(), []);
    let cast = streamed(&server);
    let listening = server.listening();
    assert_eq!(
        listening.iter().map(SocketAddr::ip).collect::<Vec<_>>(),
        [IpAddr::from(Ipv4Addr::LOCALHOST)]
    );
    server.remove(&cast);
}

#[test]
fn a_stream_past_the_most_stops_the_oldest_still_made() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let state = &cast.state;
    let stopped = |stream: &Arc<job::Stream>| stream.stopped();
    let made: Vec<_> = (0..MAX_STREAMS).map(|_| state.new_stream()).collect();
    assert!(!made.iter().any(stopped));

    let newer = state.new_stream();
    assert!(stopped(&made[0]), "the oldest stopped");
    assert!(!made[1..].iter().any(stopped));
    assert!(!stopped(&newer));

    // One that's ended leaves room: the oldest still made goes on.
    drop(newer);
    let newest = state.new_stream();
    assert!(!made[1..].iter().any(stopped) && !stopped(&newest));

    // Closing the cast stops them all, and any asked for after.
    state.close();
    assert!(made[1..].iter().all(stopped) && stopped(&newest));
    assert!(stopped(&state.new_stream()));
}

/// Each stream asked for is counted before it waits its turn at the
/// cast's streams, as `close` holds them: one waiting is counted though
/// it's made nothing yet, and one asked for once the cast is closed, and
/// stopped, is counted too.
#[test]
fn each_stream_asked_for_is_counted_before_it_waits_its_turn() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let state = Arc::clone(&cast.state);
    assert_eq!(*state.asking.lock(), 0);
    let first = state.new_stream();
    assert_eq!(*state.asking.lock(), 1);

    let streams = lock(&state.streams);
    let asked = thread::spawn({
        let state = Arc::clone(&state);
        move || state.new_stream()
    });
    drop(state.asking.wait_until(|asking| *asking == 2));
    assert_eq!(streams.len(), 1, "made nothing yet");
    drop(streams);
    let second = asked.join().unwrap();
    assert_eq!(lock(&state.streams).len(), 2);

    state.close();
    assert!(first.stopped() && second.stopped());
    assert!(state.new_stream().stopped());
    assert_eq!(*state.asking.lock(), 3, "stopped, still counted");
}

#[test]
fn a_stream_asked_for_as_the_cast_closes_is_stopped_too() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let state = Arc::clone(&cast.state);
    // As `close` does, while a stream is being asked for.
    let streams = lock(&state.streams);
    let asked = thread::spawn({
        let state = Arc::clone(&state);
        move || state.new_stream()
    });
    // It waits for the lock this holds.
    drop(state.asking.wait_until(|asking| *asking == 1));
    state.stop.store(true, Ordering::Relaxed);
    for stream in streams.iter() {
        stream.stop();
    }
    drop(streams);
    assert!(asked.join().unwrap().stopped());
}

#[test]
fn subtitles_switched_from_are_no_longer_read() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let state = &cast.state;
    let srt = SubtitleSource::File {
        path: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip.srt"),
        stream: 0,
        encoding: None,
        class: None,
    };
    let read = |source: Option<SubtitleSource>| {
        state.set_subtitles(source);
        lock(&state.subtitles).clone()
    };
    let stopped = |subtitles: &Subtitles| subtitles.stop.load(Ordering::Relaxed);
    let first = read(Some(srt.clone())).unwrap();
    let second = read(Some(srt.clone())).unwrap();
    let third = read(Some(srt.clone())).unwrap();
    assert!(stopped(&first) && stopped(&second), "those switched from");
    assert!(!stopped(&third), "the one read");
    assert!(read(None).is_none());
    assert!(stopped(&third), "switched off");

    let last = read(Some(srt.clone())).unwrap();
    assert!(!stopped(&last));
    state.close();
    assert!(stopped(&last), "the cast closed");
    assert!(stopped(&read(Some(srt)).unwrap()), "asked for after");
}

/// What's asked on `open`, read to the end of its head: what asked waits
/// for the answer.
fn asked(open: &mut TcpStream) -> String {
    let mut asked = Vec::new();
    while !asked.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        open.read_exact(&mut byte).unwrap();
        asked.push(byte[0]);
    }
    String::from_utf8(asked).unwrap()
}

/// Called off while it waits on a host that never answers, the media's
/// read is told to stop, and the cast given up on.
#[test]
fn a_cast_called_off_while_its_media_is_read_is_given_up_on_soon() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    // A host that takes the request and sends nothing back.
    let host = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let url = format!("http://{}/recording.ts", host.local_addr().unwrap());
    let request = CastRequest::new(Source::Stream { url, live: false }, Profile::default());
    let cancel = Arc::new(AtomicBool::new(false));
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    thread::scope(|scope| {
        let adding = scope.spawn(|| server.add_cancellable(request, here, &cancel));
        let (mut held, _) = host.accept().unwrap();
        let asked = asked(&mut held);
        assert!(asked.starts_with("GET /recording.ts "), "{asked}");
        assert!(!adding.is_finished(), "waits on the host");
        cancel.store(true, Ordering::Relaxed);
        crate::media::told::until(&cancel);
        assert!(adding.join().unwrap().is_err());
    });
    assert!(server.casts().is_empty());
}

/// The cast `state` is, its segments found as far as `cuts` says.
fn found_as(state: &CastState, cuts: Arc<segments::Cuts>) -> CastState {
    let output = Output::Vod(vec![Vod::new(Arc::clone(&state.media), cuts)]);
    cast_as(state, Arc::clone(&state.media), output)
}

/// `media` in segments of `kind`, as `state`'s is but for that.
fn in_segments(state: &CastState, kind: Segments) -> Arc<Media> {
    let media = &state.media;
    Arc::new(Media {
        source: media.source.clone(),
        opener: Default::default(),
        info: media.info.clone(),
        plan: media.plan.clone(),
        kind,
        segment: media.segment,
        subtitle_delay: media.subtitle_delay,
        subtitle_speed: media.subtitle_speed,
        hvcc: media.hvcc.clone(),
        text: None,
        subtitle_style: SubtitleStyle::default(),
        decoders: decoders::pool::keeping_none(),
    })
}

/// The media of `state`, its subtitles at `speed`, then `delay` seconds
/// late.
fn subtitles_timed(state: &CastState, delay: f64, speed: f64) -> Arc<Media> {
    let media = &state.media;
    Arc::new(Media {
        source: media.source.clone(),
        opener: Default::default(),
        info: media.info.clone(),
        plan: media.plan.clone(),
        kind: media.kind,
        segment: media.segment,
        subtitle_delay: delay,
        subtitle_speed: speed,
        hvcc: None,
        text: None,
        subtitle_style: SubtitleStyle::default(),
        decoders: decoders::pool::keeping_none(),
    })
}

/// The cast `state` is, of `media`, made into `output`.
fn cast_as(state: &CastState, media: Arc<Media>, output: Output) -> CastState {
    CastState {
        token: state.token.clone(),
        device: state.device,
        at: state.at,
        host: state.host,
        told: Arc::clone(&state.told),
        secure: state.secure,
        file_name: state.file_name.clone(),
        media,
        output,
        variants: vec![Variant {
            bandwidth: 1,
            codecs: None,
            supplemental: None,
            resolution: None,
            frame_rate: None,
            hdr: None,
        }],
        playing: Mutex::default(),
        left: Mutex::default(),
        hls_subtitles: true,
        request: state.request.clone(),
        stop: Arc::default(),
        streams: Mutex::default(),
        subtitles: Mutex::default(),
        beside: Mutex::default(),
        asking: Watched::default(),
    }
}

/// A response's text and whether it's to be asked for again each time.
fn listed(response: &Response) -> (String, bool) {
    let Body::Bytes(bytes) = &response.body else {
        panic!("a playlist");
    };
    let again = response
        .headers
        .iter()
        .any(|(name, value)| name == "Cache-Control" && value == "no-cache");
    (String::from_utf8(bytes.to_vec()).unwrap(), again)
}

/// While its keyframes are found, a cast serves the segments found, and
/// their subtitles, in playlists asked for again each time, and serves all
/// of them once all are found.
#[test]
fn serves_the_segments_found_as_they_are() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let found = |end: f64| segments::Timeline {
        starts: vec![0.0, 1.0],
        end,
        keyframes: None,
        forced: Vec::new(),
    };
    let cuts = segments::Cuts::scanned_as(found(1.0), 1.0);
    let state = found_as(&cast.state, Arc::clone(&cuts));
    let Output::Vod(versions) = &state.output else {
        unreachable!();
    };
    state.set_subtitles(Some(SubtitleSource::File {
        path: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/clip.srt"),
        stream: 0,
        encoding: None,
        class: None,
    }));
    let status = |name: &str| match state.respond_subtitles(name) {
        Some(response) => response.status,
        None => state.respond_vod(versions, name, false).status,
    };

    let (playlist, again) = listed(&state.respond_vod(versions, "video.m3u8", false));
    assert!(again && playlist.contains("#EXT-X-PLAYLIST-TYPE:EVENT"));
    assert!(playlist.ends_with("\n0.ts\n"), "{playlist}");
    let (subtitles, again) = listed(&state.respond_subtitles("subs.m3u8").unwrap());
    assert!(again && subtitles.ends_with("\ns0.vtt\n"), "{subtitles}");
    assert_eq!(status("s0.vtt"), 200);
    assert_eq!((status("1.ts"), status("s1.vtt")), (404, 404), "not yet");

    cuts.found_as(found(2.0), true);
    let (playlist, again) = listed(&state.respond_vod(versions, "video.m3u8", false));
    assert!(!again && playlist.ends_with("\n1.ts\n#EXT-X-ENDLIST\n"));
    let (subtitles, again) = listed(&state.respond_subtitles("subs.m3u8").unwrap());
    assert!(!again && subtitles.ends_with("\ns1.vtt\n#EXT-X-ENDLIST\n"));
    assert_eq!(status("s1.vtt"), 200);
    assert_eq!(
        (status("2.ts"), status("s2.vtt")),
        (404, 404),
        "past the last"
    );
    state.close();
}

/// A HEAD of a segment makes nothing: one not made is answered at once,
/// of no length known; once a GET has made it, as the GET was; one past
/// the last isn't there.
#[test]
fn a_head_of_a_segment_makes_nothing() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let found = segments::Timeline {
        starts: vec![0.0, 1.0],
        end: 2.0,
        keyframes: None,
        forced: Vec::new(),
    };
    let cuts = segments::Cuts::scanned_as(found.clone(), 1.0);
    cuts.found_as(found, true);
    let state = found_as(&cast.state, cuts);
    let Output::Vod(versions) = &state.output else {
        unreachable!();
    };
    let vod = &versions[0];
    let head = state.respond_vod(versions, "1.ts", true);
    assert_eq!(vod.waits(), 0, "answered at once");
    assert_eq!(head.status, 200);
    assert!(matches!(head.body, Body::Stream(_)), "of no length known");
    assert!(head.headers.iter().any(|(name, _)| name == "Content-Type"));
    assert!(vod.made(1).is_none(), "nothing made");

    let got = state.respond_vod(versions, "1.ts", false);
    let Body::Bytes(bytes) = &got.body else {
        panic!("a segment made, {}", got.status);
    };
    let head = state.respond_vod(versions, "1.ts", true);
    let Body::Bytes(again) = &head.body else {
        panic!("its length known once made");
    };
    assert!(Arc::ptr_eq(bytes, again));
    assert_eq!(
        state.respond_vod(versions, "2.ts", true).status,
        404,
        "past the last"
    );
    state.close();
}

/// A HEAD of an init segment, or of a live cast's segment, makes
/// nothing, and starts nothing: it's answered at once, of no length known.
#[test]
fn a_head_of_an_init_segment_or_a_live_one_makes_nothing() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let media = in_segments(&cast.state, Segments::Fmp4);
    let found = segments::Timeline {
        starts: vec![0.0, 1.0],
        end: 2.0,
        keyframes: None,
        forced: Vec::new(),
    };
    let cuts = segments::Cuts::scanned_as(found.clone(), 1.0);
    cuts.found_as(found, true);
    let vod = Vod::new(Arc::clone(&media), cuts);
    let state = cast_as(
        &cast.state,
        Arc::clone(&media),
        Output::Vod(vec![Arc::clone(&vod)]),
    );
    let head = state.respond_vod(std::slice::from_ref(&vod), "init.mp4", true);
    assert!(matches!((head.status, &head.body), (200, Body::Stream(_))));
    assert!(vod.made_init().is_none(), "nothing made");
    assert_eq!(vod.waits(), 0, "answered at once");
    state.close();

    let live = Live::new(Arc::clone(&media));
    let state = cast_as(&cast.state, media, Output::Live(Arc::clone(&live)));
    for name in ["init.mp4", "0.m4s", "3.m4s"] {
        let head = state.respond_live(&live, name, true);
        assert!(
            matches!((head.status, &head.body), (200, Body::Stream(_))),
            "{name}"
        );
    }
    assert!(
        live.made(0).is_none() && live.made_init().is_none(),
        "nothing made"
    );
    assert_eq!(live.waits(), 0, "answered at once");
    state.close();
}

/// A cast whose subtitles are what `read` reads, and its cuts' segments,
/// starting at `starts`, all found, up to `end`.
fn reading_as(
    cast: &Cast,
    (starts, end): (Vec<f64>, f64),
    read: impl FnOnce(&Reading) -> Result<Vec<Cue>, Error> + Send + 'static,
) -> CastState {
    let found = segments::Timeline {
        starts,
        end,
        keyframes: None,
        forced: Vec::new(),
    };
    let cuts = segments::Cuts::scanned_as(found.clone(), 1.0);
    cuts.found_as(found, true);
    let state = found_as(&cast.state, cuts);
    *lock(&state.subtitles) = Some(Arc::new(Subtitles {
        name: "Subtitles".into(),
        language: None,
        // Its time never passing: what's served waits only for what's
        // read, or waits on.
        reading: Reading::timed_by(read, Clock::stepped(Instant::now())),
        stop: Arc::default(),
        delayed: Mutex::default(),
    }));
    state
}

/// The body of what's served for `name`, served whole.
fn served_text(state: &CastState, name: &str) -> String {
    let response = state.respond_subtitles(name).unwrap();
    assert_eq!(response.status, 200, "{name}");
    let Body::Bytes(bytes) = &response.body else {
        panic!("a body");
    };
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// A cue of `text`, from `start` to `end`.
fn said(start: f64, end: f64, text: &str) -> (f64, Option<f64>, Vec<::subtitles::Text>) {
    let text = ::subtitles::text::parse_plain(text).unwrap();
    (start, Some(end), vec![text])
}

/// Delayed cues are kept while what they're delayed from is what's read,
/// delayed by as much, and delayed again once more's read or by another
/// delay; with none, they're as read. What they're delayed from isn't
/// held, so more's added to it in place.
#[test]
fn delayed_cues_are_delayed_again_only_once_others_are_read() {
    let subtitles = Subtitles {
        name: "Subtitles".into(),
        language: None,
        reading: Reading::read_by(|_| Ok(Vec::new())),
        stop: Arc::default(),
        delayed: Mutex::default(),
    };
    let cue = |start, end| Cue {
        start,
        end,
        texts: Vec::new(),
    };
    let mut read = Arc::new(vec![cue(1.0, 2.0)]);
    let once = subtitles.delayed(Arc::clone(&read), 0.5, 1.0);
    assert_eq!((once[0].start, once[0].end), (1.5, 2.5));
    let again = subtitles.delayed(Arc::clone(&read), 0.5, 1.0);
    assert!(Arc::ptr_eq(&again, &once), "kept");
    assert_eq!(Arc::strong_count(&read), 1, "what they're from not held");

    Arc::make_mut(&mut read).push(cue(3.0, 4.0));
    let more = subtitles.delayed(Arc::clone(&read), 0.5, 1.0);
    assert_eq!(more.len(), 2, "more read");
    let earlier = subtitles.delayed(Arc::clone(&read), -1.5, 1.0);
    assert_eq!(
        (earlier[0].start, earlier[0].end),
        (0.0, 0.5),
        "another delay"
    );
    let sped = subtitles.delayed(Arc::clone(&read), -1.5, 2.0);
    assert_eq!((sped[0].start, sped[0].end), (0.5, 2.5), "another speed");
    let sped = subtitles.delayed(Arc::clone(&read), 0.0, 2.0);
    assert_eq!((sped[0].start, sped[0].end), (2.0, 4.0), "a speed alone");
    let none = subtitles.delayed(Arc::clone(&read), 0.0, 1.0);
    assert!(Arc::ptr_eq(&none, &read), "none");
    subtitles.stop.store(true, Ordering::Relaxed);
}

/// Subtitles served delayed are delayed once for as long as the same are
/// read: the whole of them, twice, are the same, and kept.
#[test]
fn subtitles_served_delayed_are_delayed_once_while_the_same_are_read() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let state = reading_as(&cast, (vec![0.0, 1.0], 2.0), |reading| {
        let mut gathered = subtitles::Gathered::handing_on(Some(reading));
        gathered.take(said(0.2, 0.8, "One"));
        Ok(gathered.cues())
    });
    let delayed = cast_as(
        &state,
        subtitles_timed(&state, 0.5, 1.0),
        Output::File(PathBuf::new()),
    );
    let subtitles = lock(&state.subtitles).clone();
    lock(&delayed.subtitles).clone_from(&subtitles);
    let first = served_text(&delayed, "subs.vtt");
    assert!(first.contains("00:00:00.700 --> 00:00:01.300"), "{first}");
    let kept = lock(&subtitles.as_ref().unwrap().delayed)
        .as_ref()
        .map(|kept| Arc::clone(&kept.cues));
    assert!(kept.is_some(), "kept");
    assert_eq!(served_text(&delayed, "subs.vtt"), first);
    let still = lock(&subtitles.as_ref().unwrap().delayed)
        .as_ref()
        .map(|kept| Arc::clone(&kept.cues));
    assert!(Arc::ptr_eq(&kept.unwrap(), &still.unwrap()), "delayed once");
    state.close();
}

/// A segment's subtitles are served once they're read past its end,
/// though the rest aren't read yet; one further on waits till they are.
#[test]
fn serves_a_segments_subtitles_once_theyre_read_past_its_end() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let (go, held) = std::sync::mpsc::channel::<()>();
    let state = reading_as(&cast, (vec![0.0, 1.0, 2.0], 3.0), move |reading| {
        let mut gathered = subtitles::Gathered::handing_on(Some(reading));
        gathered.take(said(0.2, 0.8, "One"));
        gathered.take(said(1.5, 1.9, "Two"));
        // A big file far away.
        held.recv().unwrap();
        gathered.take(said(2.5, 2.9, "Three"));
        Ok(gathered.cues())
    });
    let state = Arc::new(state);
    let reading = Arc::clone(&lock(&state.subtitles).as_ref().unwrap().reading);
    let first = served_text(&state, "s0.vtt");
    assert!(first.contains("One") && !first.contains("Two"), "{first}");
    // Read up to 1.5: not past the second's end.
    let waits = reading.waits();
    let second = std::thread::spawn({
        let state = Arc::clone(&state);
        move || served_text(&state, "s1.vtt")
    });
    reading.waited(waits + 1);
    assert!(!second.is_finished(), "served before it's read");
    go.send(()).unwrap();
    let second = second.join().unwrap();
    assert!(
        second.contains("Two") && !second.contains("Three"),
        "{second}"
    );
    assert!(served_text(&state, "s2.vtt").contains("Three"));
    assert!(served_text(&state, "subs.vtt").contains("One"));
    state.close();
}

/// Subtitles' delay and speed, and how far into them the end of the first
/// segment, a second long, is by those.
const SEGMENT_ENDS: [((f64, f64), f64); 7] = [
    ((0.0, 0.5), 2.0),
    ((0.25, 0.5), 1.5),
    ((0.0, 2.0), 0.5),
    ((-1.0, 2.0), 1.0),
    ((0.0, 1.0), 1.0),
    ((0.5, 1.0), 0.5),
    ((-0.5, 1.0), 1.5),
];

/// A cast whose first segment ends at 1, its subtitles read by `read` and
/// shown by `timed`, their delay and speed.
fn read_and_timed(
    cast: &Cast,
    (delay, speed): (f64, f64),
    read: impl FnOnce(&Reading) -> Result<Vec<Cue>, Error> + Send + 'static,
) -> (CastState, Arc<Reading>) {
    let state = reading_as(cast, (vec![0.0, 1.0], 2.0), read);
    let media = subtitles_timed(&state, delay, speed);
    let found = segments::Timeline {
        starts: vec![0.0, 1.0],
        end: 2.0,
        keyframes: None,
        forced: Vec::new(),
    };
    let cuts = segments::Cuts::scanned_as(found.clone(), 1.0);
    cuts.found_as(found, true);
    let output = Output::Vod(vec![Vod::new(Arc::clone(&media), cuts)]);
    let timed = cast_as(&state, media, output);
    let subtitles = lock(&state.subtitles).clone().unwrap();
    let reading = Arc::clone(&subtitles.reading);
    *lock(&timed.subtitles) = Some(subtitles);
    (timed, reading)
}

/// A segment waits for all the cues that show in it by their speed and
/// delay, though those read so far are past its own end.
#[test]
fn a_segment_waits_for_the_cues_their_speed_and_delay_put_in_it() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    for (timed, end) in SEGMENT_ENDS {
        let (go_on, waits) = std::sync::mpsc::channel();
        let (state, reading) = read_and_timed(&cast, timed, move |reading| {
            let mut gathered = subtitles::Gathered::handing_on(Some(reading));
            gathered.take(said(end - 0.4, end - 0.3, "First"));
            // The rest is read once the segment waits for it.
            reading.waited(waits.recv().unwrap());
            gathered.take(said(end - 0.2, end - 0.1, "Last"));
            gathered.take(said(end + 0.1, end + 0.2, "Next"));
            Ok(gathered.cues())
        });
        reading.read_past(end - 0.4).unwrap();
        go_on.send(reading.waits() + 1).unwrap();
        let first = served_text(&state, "s0.vtt");
        assert!(
            first.contains("First") && first.contains("Last"),
            "{timed:?}: {first}"
        );
        assert!(!first.contains("Next"), "{timed:?}: {first}");
        assert!(served_text(&state, "s1.vtt").contains("Next"), "{timed:?}");
        state.close();
    }
}

/// A segment waits for no cue past those that show in it by their speed
/// and delay, though its own end isn't read yet.
#[test]
fn a_segment_waits_for_no_cue_their_speed_and_delay_put_past_it() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    for (timed, end) in SEGMENT_ENDS {
        let (go_on, waits) = std::sync::mpsc::channel();
        let (state, reading) = read_and_timed(&cast, timed, move |reading| {
            let mut gathered = subtitles::Gathered::handing_on(Some(reading));
            gathered.take(said(end - 0.2, end - 0.1, "Last"));
            gathered.take(said(end + 0.1, end + 0.2, "Next"));
            // What waits for more fails.
            reading.waited(waits.recv().unwrap());
            Err(Error::Source("waited for more".into()))
        });
        reading.read_past(end).unwrap();
        go_on.send(reading.waits() + 1).unwrap();
        let status = state.respond_subtitles("s0.vtt").unwrap().status;
        assert_eq!(status, 200, "{timed:?}");
        let first = served_text(&state, "s0.vtt");
        assert!(
            first.contains("Last") && !first.contains("Next"),
            "{timed:?}: {first}"
        );
        assert!(reading.cues().is_err(), "{timed:?}");
        state.close();
    }
}

/// Subtitles that stop being read partway aren't served, read or not.
#[test]
fn serves_no_subtitles_that_stopped_being_read() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let state = reading_as(&cast, (vec![0.0, 1.0], 2.0), |reading| {
        let mut gathered = subtitles::Gathered::handing_on(Some(reading));
        gathered.take(said(0.2, 0.8, "One"));
        gathered.take(said(1.5, 1.9, "Two"));
        Err(Error::Source("the file went away".into()))
    });
    let subtitles = lock(&state.subtitles).clone().unwrap();
    assert!(subtitles.reading.read_past(f64::INFINITY).is_err());
    for name in ["s0.vtt", "s1.vtt", "subs.vtt", "subs.srt"] {
        let response = state.respond_subtitles(name).unwrap();
        assert_eq!(response.status, 500, "{name}");
    }
    state.close();
}

#[test]
fn reads_time_seeks() {
    assert_eq!(npt_start("npt=12.5-"), Some(12.5));
    assert_eq!(npt_start("npt=0:01:02.5-30"), Some(62.5));
    assert_eq!(npt_start("npt=-"), Some(0.0));
    assert_eq!(npt_start("bytes=0-"), None);
    assert_eq!(npt_start("npt=abc-"), None);
}

#[test]
fn names_segments() {
    assert_eq!(segment_number("12.ts", Segments::Ts), Some(12));
    assert_eq!(segment_number("3.m4s", Segments::Fmp4), Some(3));
    assert_eq!(segment_number("3.ts", Segments::Fmp4), None);
    assert_eq!(segment_number("x.ts", Segments::Ts), None);
}

#[test]
fn subtitles_drawn_in_go_as_the_apps_text_does_else_as_by_default() {
    let mut request = CastRequest::new(Source::File(fixture()), Profile::default());
    assert_eq!(subtitle_style(&request), SubtitleStyle::default());
    let high = SubtitleStyle {
        position: 0.3,
        ..SubtitleStyle::default()
    };
    request.text = Some(TextDrawing {
        typesetter: Arc::new(crate::text::tests::Bars::default()),
        style: high.clone(),
        always: false,
    });
    assert_eq!(subtitle_style(&request), high);
}

#[test]
fn its_load_counts_the_casts_it_serves_and_the_connections_open() {
    let server = Server::on(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)));
    assert_eq!(server.load(), Load::default());
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let cast = server
        .add(
            CastRequest::new(Source::File(fixture()), Profile::default()),
            here,
        )
        .unwrap();
    let url = cast.url();
    let (at, path) = url["http://".len()..].split_once('/').unwrap();
    let mut connection = TcpStream::connect(at).unwrap();
    write!(connection, "HEAD /{path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    // Answered, so taken, and kept open for the next request.
    let mut head = Vec::new();
    let mut byte = [0];
    while !head.ends_with(b"\r\n\r\n") {
        std::io::Read::read_exact(&mut connection, &mut byte).unwrap();
        head.push(byte[0]);
    }
    assert!(
        head.starts_with(b"HTTP/1.1 200"),
        "{}",
        String::from_utf8_lossy(&head)
    );
    // The file goes as it is, with no job making it.
    assert_eq!(
        server.load(),
        Load {
            casts: 1,
            connections: 1,
            jobs: 0,
        }
    );
}

#[test]
fn a_cast_removed_counts_nothing_nor_does_its_connection() {
    let server = Server::on(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)));
    let cast = streamed(&server);
    let port = port_of(&server).unwrap();
    let _connection = TcpStream::connect(local(port)).unwrap();
    server.remove(&cast);
    assert_eq!(server.load(), Load::default());
}

/// A name is of the cast's own version of its video, or of a lighter one
/// under its number, written one way alone.
#[test]
fn a_name_is_of_a_version_by_its_number_alone() {
    assert_eq!(version_of("video.m3u8"), Some((0, "video.m3u8")));
    assert_eq!(version_of("1/video.m3u8"), Some((1, "video.m3u8")));
    assert_eq!(version_of("12/3.ts"), Some((12, "3.ts")));
    assert_eq!(version_of("1/2/3.ts"), Some((1, "2/3.ts")));
    for other in [
        "0/video.m3u8",
        "01/video.m3u8",
        "+1/video.m3u8",
        "-1/video.m3u8",
        "a/video.m3u8",
        "/video.m3u8",
    ] {
        assert_eq!(version_of(other), None, "{other}");
    }
}

/// Two versions of the clip, in HLS segments of `kind`, cut as `found`
/// says, all of them found if `done`: in `cast`'s state.
fn two_versions(
    cast: &Cast,
    kind: Segments,
    found: segments::Timeline,
    done: bool,
) -> (CastState, Vec<Arc<Vod>>) {
    versions_of(cast, kind, found, done, (2, true))
}

/// Two versions of the clip's sound alone, which segments can be cut
/// anywhere in, as `two_versions` makes them.
fn two_of_its_sound(
    cast: &Cast,
    kind: Segments,
    found: segments::Timeline,
    done: bool,
) -> (CastState, Vec<Arc<Vod>>) {
    versions_of(cast, kind, found, done, (2, false))
}

/// `count` versions of the clip, its video too if `video`, as
/// `two_versions` says.
fn versions_of(
    cast: &Cast,
    kind: Segments,
    found: segments::Timeline,
    done: bool,
    (count, video): (usize, bool),
) -> (CastState, Vec<Arc<Vod>>) {
    let media = in_segments(&cast.state, kind);
    let media = Arc::new(Media {
        source: media.source.clone(),
        opener: Default::default(),
        info: media.info.clone(),
        plan: Plan {
            delivery: Delivery::Hls(kind),
            video: media.plan.video.clone().filter(|_| video),
            ..media.plan.clone()
        },
        kind,
        segment: media.segment,
        subtitle_delay: 0.0,
        subtitle_speed: 1.0,
        hvcc: media.hvcc.clone(),
        text: None,
        subtitle_style: SubtitleStyle::default(),
        decoders: decoders::pool::keeping_none(),
    });
    let cuts = segments::Cuts::scanned_as(found.clone(), 1.0);
    if done {
        cuts.found_as(found, true);
    }
    let versions = Vod::versions((0..count).map(|_| Arc::clone(&media)), &cuts);
    let state = cast_as(&cast.state, media, Output::Vod(versions.clone()));
    (state, versions)
}

/// Each version is served under its number: its playlist, and segments
/// made as they're asked for; a number of none isn't, nor is a master
/// playlist but the cast's own. Asking for a segment of one stops the
/// job of the one before, whose next segment isn't known, and a request
/// of it is answered again; the one moved from is made on, by its own
/// job where the one moved to needs none, till `OVERLAP` past where the
/// device moved.
#[test]
fn serves_each_version_and_stops_the_jobs_of_those_not_played() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    // Where the second segment ends isn't known: a job waits after the
    // first till it's stopped.
    let found = segments::Timeline {
        starts: vec![0.0, 1.0],
        end: 1.0,
        keyframes: None,
        forced: Vec::new(),
    };
    let (state, versions) = two_versions(&cast, Segments::Ts, found, false);
    let status = |name: &str| state.respond_vod(&versions, name, false).status;
    let own = listed(&state.respond_vod(&versions, "video.m3u8", false));
    let lighter = listed(&state.respond_vod(&versions, "1/video.m3u8", false));
    assert_eq!(own, lighter);
    assert_eq!(status("master.m3u8"), 200);
    for none in ["2/video.m3u8", "1/master.m3u8", "0/video.m3u8", "1/1.ts"] {
        assert_eq!(status(none), 404, "{none}");
    }

    assert_eq!(status("0.ts"), 200);
    assert!(versions[0].running(), "waiting to know where the next ends");
    assert_eq!(status("1/0.ts"), 200);
    assert!(!versions[0].running(), "stopped");
    assert!(versions[1].running());
    assert_eq!(*lock(&state.playing), Some(1));
    // Back to the first, which has the segment kept.
    assert_eq!(status("0.ts"), 200);
    assert!(versions[1].running(), "made on");
    let till = crate::job::OVERLAP;
    assert!(versions[1].makes_past(till - 1) && !versions[1].makes_past(till));
    assert_eq!(*lock(&state.playing), Some(0));
    state.close();
}

/// The load counts the job of each version making segments: both, where
/// each is asked for at once, before either stops the other's.
#[test]
fn its_load_counts_the_job_of_each_version() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let found = segments::Timeline {
        starts: vec![0.0, 1.0],
        end: 1.0,
        keyframes: None,
        forced: Vec::new(),
    };
    let (state, versions) = two_versions(&cast, Segments::Ts, found, false);
    let state = Arc::new(state);
    lock(&server.shared.casts).insert(state.token.clone(), Arc::clone(&state));
    assert_eq!(server.load().jobs, 0);
    for vod in &versions {
        assert!(!vod.segment(0).unwrap().is_empty());
    }
    assert_eq!(server.load().jobs, 2);
    state.close();
}

/// The init segment of a version the device moves to is made where it
/// plays the one before, not from the start.
#[test]
fn a_version_moved_to_makes_its_init_segment_where_the_device_plays() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let found = segments::Timeline {
        starts: vec![0.0, 1.0],
        end: 2.0,
        keyframes: None,
        forced: Vec::new(),
    };
    let (state, versions) = two_versions(&cast, Segments::Fmp4, found, true);
    let status = |name: &str| state.respond_vod(&versions, name, false).status;
    assert_eq!(status("1.m4s"), 200);
    assert_eq!(status("1/init.mp4"), 200);
    assert_eq!(versions[1].wanted(), 1);
    assert!(versions[1].made(0).is_none(), "nothing made before it");
    state.close();
}

/// The init segment of a version the device moves to in MP4 is made by
/// a job that makes the version it moves from too, as it does the next
/// segments, till `OVERLAP` past where the device plays it: that one's own
/// job stops.
#[test]
fn a_version_moved_to_in_mp4_has_the_one_moved_from_made_with_it_from_its_init_segment() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let (state, versions) = two_of_its_sound(&cast, Segments::Fmp4, quarters(true), true);
    let status = |name: &str| state.respond_vod(&versions, name, false).status;
    assert_eq!(status("1.m4s"), 200);
    assert_eq!(status("1/init.mp4"), 200);
    assert!(versions[0].running(), "made with the other");
    let till = 1 + crate::job::OVERLAP;
    assert!(versions[0].makes_past(till - 1) && !versions[0].makes_past(till));
    state.close();
}

/// The version the device moved from is made with the one it moved to as
/// it plays that, segment after segment, till `OVERLAP` past where it
/// moved, as far as the other is made.
#[test]
fn the_version_moved_from_is_made_on_as_the_device_plays_the_one_moved_to() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let (state, versions) = two_of_its_sound(&cast, Segments::Ts, quarters(true), true);
    let status = |name: &str| state.respond_vod(&versions, name, false).status;
    assert_eq!(status("0.ts"), 200);
    for segment in 1..=4 {
        assert_eq!(status(&format!("1/{segment}.ts")), 200);
    }
    versions[0].idle();
    let till = 1 + crate::job::OVERLAP;
    assert!(versions[0].made(till - 1).is_some(), "made with the other");
    assert!(versions[0].made(till).is_none());
    state.close();
}

/// The device coming back to the version it moved from, made with the
/// one it moved to, has that one made on as far, till `OVERLAP` past
/// where it came back.
#[test]
fn coming_back_to_the_version_moved_from_has_the_other_made_on() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let (state, versions) = two_of_its_sound(&cast, Segments::Ts, quarters(true), true);
    let status = |name: &str| state.respond_vod(&versions, name, false).status;
    assert_eq!(status("0.ts"), 200);
    assert_eq!(status("1/1.ts"), 200);
    assert_eq!(status("2.ts"), 200);
    assert!(versions[1].running(), "made on");
    let till = 2 + crate::job::OVERLAP;
    assert!(versions[1].makes_past(till - 1) && !versions[1].makes_past(till));
    state.close();
}

/// In MP4, it's so from the request for its init segment on.
#[test]
fn coming_back_in_mp4_has_the_other_made_on_from_the_init_segment() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let (state, versions) = two_of_its_sound(&cast, Segments::Fmp4, quarters(true), true);
    let status = |name: &str| state.respond_vod(&versions, name, false).status;
    for name in ["init.mp4", "0.m4s", "1/init.mp4", "1/1.m4s", "init.mp4"] {
        assert_eq!(status(name), 200, "{name}");
    }
    assert!(versions[1].running(), "made on");
    let till = 1 + crate::job::OVERLAP;
    assert!(versions[1].makes_past(till - 1) && !versions[1].makes_past(till));
    state.close();
}

/// A version the device moved on from, to a third, is no longer made
/// with the one it moved to; the one it moved from last is.
#[test]
fn a_version_moved_on_from_is_no_longer_made() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let found = quarters(true);
    let (state, versions) = versions_of(&cast, Segments::Ts, found, true, (3, false));
    let status = |name: &str| state.respond_vod(&versions, name, false).status;
    assert_eq!(status("0.ts"), 200);
    assert_eq!(status("1/1.ts"), 200);
    assert_eq!(status("2/2.ts"), 200);
    versions[0].idle();
    assert!(versions[0].made(1 + crate::job::OVERLAP - 1).is_none());
    assert!(versions[1].running(), "the one moved from last");
    state.close();
}

/// What `response` sends, made at once.
fn sent(response: &Response) -> &[u8] {
    let Body::Bytes(bytes) = &response.body else {
        panic!("made at once");
    };
    bytes
}

/// The clip's two seconds in segments a quarter of a second long: all
/// of them, or the first's start alone.
fn quarters(all: bool) -> segments::Timeline {
    let count = if all { 8 } else { 1 };
    segments::Timeline {
        starts: (0..count).map(|n| f64::from(n) / 4.0).collect(),
        end: if all { 2.0 } else { 0.0 },
        keyframes: None,
        forced: Vec::new(),
    }
}

/// A device moving to another version at each segment, as one does as
/// its network changes, back, and to the same segment of the other, has
/// each request answered, each version's init segment first where it's
/// in MP4. The version it doesn't play is made no further than `OVERLAP`
/// segments past where the device moved from it.
#[test]
fn a_device_moving_between_versions_at_each_segment_has_each_answered() {
    for kind in [Segments::Ts, Segments::Fmp4] {
        let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
        let cast = streamed(&server);
        let (state, versions) = two_of_its_sound(&cast, kind, quarters(true), true);
        let extension = crate::playlist::extension(kind);
        let moves = [(0, 0), (1, 1), (2, 0), (2, 1), (3, 1), (4, 0), (7, 1)];
        let mut on = None;
        for (segment, version) in moves {
            let prefix = if version == 0 {
                String::new()
            } else {
                format!("{version}/")
            };
            if kind == Segments::Fmp4 && on != Some(version) {
                let init = state.respond_vod(&versions, &format!("{prefix}init.mp4"), false);
                assert_eq!(init.status, 200, "{kind:?}: {version}");
                assert!(!sent(&init).is_empty(), "{kind:?}: {version}");
            }
            on = Some(version);
            let name = format!("{prefix}{segment}.{extension}");
            let answer = state.respond_vod(&versions, &name, false);
            assert_eq!(answer.status, 200, "{kind:?}: {name}");
            assert!(!sent(&answer).is_empty(), "{kind:?}: {name}");
            assert_eq!(*lock(&state.playing), Some(version), "{kind:?}: {name}");
            let past = segment + crate::job::OVERLAP;
            assert!(!versions[1 - version].makes_past(past), "{kind:?}: {name}");
        }
        state.close();
    }
}

/// A request still waiting on the version the device moves from, as it
/// moves on before what it asked for comes, is answered, however often
/// it asks for the other meanwhile: here MP4's init segment, which waits
/// for the first segment to be cut, as a segment not listed yet isn't
/// asked for. That version's job stops once it's answered, and the
/// other's goes on.
#[test]
fn a_request_waiting_as_the_device_moves_to_another_version_is_answered() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = streamed(&server);
    let (state, versions) = two_of_its_sound(&cast, Segments::Fmp4, quarters(false), false);
    let cuts = versions[0].cuts();
    thread::scope(|scope| {
        let asking = scope.spawn(|| state.respond_vod(&versions, "init.mp4", false));
        // Its job waits to know where the first segment ends.
        cuts.waiting_knowing(1);
        state.plays(&versions, 1, 0);
        state.plays(&versions, 1, 0);
        assert!(versions[0].running(), "kept for the request");
        cuts.found_as(quarters(true), true);
        let answer = asking.join().unwrap();
        assert_eq!(answer.status, 200);
        assert!(!sent(&answer).is_empty());
    });
    assert!(!versions[0].running(), "stopped once it's answered");
    assert_eq!(state.respond_vod(&versions, "1/1.m4s", false).status, 200);
    assert!(versions[1].running());
    assert!(!versions[0].running());
    state.close();
}

/// `url`'s path, asked at this computer's `port`: where a device that
/// isn't this computer's own (loopback) is told to ask, which isn't
/// reached here.
fn at_this_computer(url: &str, port: u16) -> String {
    let (scheme, rest) = url.split_once("://").unwrap();
    let path = &rest[rest.find('/').unwrap()..];
    format!("{scheme}://{}{path}", local(port))
}

/// Each container goes to a player as its file, served whole, whatever
/// is asked: its subtitles, delayed sound and picked streams are the
/// player's to show.
#[test]
fn every_container_goes_to_a_player_as_its_file() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    for name in [
        "clip.mp4",
        "clip-subs.mkv",
        "clip-dvdsub.mkv",
        "uncommon-order.mov",
        "tone.m4a",
        "tune.flac",
        "western-tags.wav",
    ] {
        let path = crate::tests::fixture(name);
        let request = CastRequest {
            audio: Pick::Off,
            subtitles: Some(srt()),
            audio_delay: 0.3,
            ..CastRequest::new(Source::File(path.clone()), Profile::player())
        };
        let cast = server.add(request, here).unwrap();
        assert_eq!(cast.plan().delivery, Delivery::File, "{name}");
        assert_eq!(cast.plan().describe(), "as is", "{name}");
        assert_eq!(cast.webvtt_url(), None, "{name}: subtitles served");
        let reply = crate::tests::get_from(&cast, &cast.url());
        assert_eq!(reply.status, 200, "{name}");
        assert_eq!(reply.body, std::fs::read(&path).unwrap(), "{name}");
        server.remove(&cast);
    }
}

/// A stream goes to a player by its own URL, with its subtitles, which
/// the player shows: nothing is listened for it.
#[test]
fn a_stream_goes_to_a_player_by_its_url() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let url = crate::tests::streamed("clip-subs.mkv");
    let request = CastRequest {
        subtitles: Some(srt()),
        audio_delay: -0.2,
        ..CastRequest::new(
            Source::Stream {
                url: url.clone(),
                live: false,
            },
            Profile::player(),
        )
    };
    let cast = server
        .add(request, SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .unwrap();
    assert_eq!(cast.plan().delivery, Delivery::Direct);
    assert_eq!(cast.url(), url);
    assert_eq!(port_of(&server), None, "listened for");
    server.set_subtitles(&cast, Some(srt())).unwrap();
    assert_eq!(port_of(&server), None, "listened for its subtitles");
}

/// A file's extension is in its URL only where that takes it as it is: one
/// with another plays by a name without it.
#[test]
fn a_files_extension_is_in_its_url_only_where_it_can_be() {
    let named = |name: &str| file_name(&Source::File(PathBuf::from("/films").join(name)));
    assert_eq!(named("film.mkv"), "media.mkv");
    assert_eq!(named("Film.MP4"), "media.mp4");
    for name in [
        "film",
        "film.a b?c",
        "film.a#b",
        "film.a%20",
        "film.мп4",
        "film.",
        "film.toolongtobe",
    ] {
        assert_eq!(named(name), "media", "{name}");
    }

    let folder = std::env::temp_dir().join(format!("extension-in-url-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let odd = folder.join("film.a b?c");
    std::fs::copy(fixture(), &odd).unwrap();
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = server
        .add(
            CastRequest::new(Source::File(odd), Profile::default()),
            SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        )
        .unwrap();
    assert!(cast.url().ends_with("/media"), "{}", cast.url());
    let reply = crate::tests::get(&cast.url());
    assert_eq!(reply.status, 200);
    assert_eq!(reply.body, std::fs::read(fixture()).unwrap());
    let _ = std::fs::remove_dir_all(&folder);
}

/// A file beside a cast's media is served as it is, under the cast's
/// token, to the cast's device alone, and only while the cast is.
#[test]
fn a_file_beside_is_served_to_its_casts_device_alone() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let stream = Source::Stream {
        url: crate::tests::streamed("clip.mp4"),
        live: false,
    };
    let cast = server
        .add(CastRequest::new(stream, Profile::player()), here)
        .unwrap();
    assert_eq!(port_of(&server), None, "nothing to serve yet");

    let SubtitleSource::File { path, .. } = srt() else {
        unreachable!()
    };
    let url = server.add_beside(&cast, &path).unwrap();
    let port = port_of(&server).expect("listening for it");
    assert_eq!(url, format!("{}beside1.srt", cast.state.base()));
    let reply = crate::tests::get_from(&cast, &url);
    assert_eq!(reply.status, 200);
    assert_eq!(reply.body, std::fs::read(&path).unwrap());
    assert_eq!(
        reply.header("Content-Type"),
        Some("application/x-subrip; charset=utf-8")
    );
    assert_eq!(server.add_beside(&cast, &path).unwrap(), url, "served once");

    // Not under another cast's token, nor to another cast's device.
    let other = server
        .add(
            CastRequest::new(Source::File(fixture()), Profile::player()),
            here,
        )
        .unwrap();
    let under_other = crate::tests::sibling(&other.url(), "beside1.srt");
    assert_eq!(crate::tests::get_from(&other, &under_other).status, 404);
    let elsewhere = server
        .add(
            CastRequest::new(Source::File(fixture()), Profile::player()),
            SocketAddr::from(([127, 0, 0, 2], 0)),
        )
        .unwrap();
    let theirs = server.add_beside(&elsewhere, &path).unwrap();
    let asked_here = at_this_computer(&theirs, port);
    let certificate = cast.certificate_of(&url).unwrap().to_owned();
    let get = |url: &str| crate::tests::try_get_proven(&certificate, url).unwrap();
    assert_eq!(get(&asked_here).status, 404, "{asked_here}");

    // Gone with its cast.
    server.remove(&cast);
    assert_eq!(get(&url).status, 404);
    assert!(
        server.add_beside(&cast, &path).is_err(),
        "a cast not served"
    );
    let missing = path.with_extension("missing");
    assert!(server.add_beside(&other, &missing).is_err(), "no file");
}

/// A picture beside media the device fetches itself is served as a file
/// beside it is: to its device, under its token, till the cast is gone.
#[test]
fn a_picture_beside_is_served_to_its_casts_device() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let stream = Source::Stream {
        url: crate::tests::streamed("clip.mp4"),
        live: false,
    };
    let cast = server
        .add(CastRequest::new(stream, Profile::player()), here)
        .unwrap();
    assert_eq!(port_of(&server), None, "nothing to serve yet");

    let jpeg = [&[0xff, 0xd8, 0xff, 0xe0][..], &[7; 5000]].concat();
    let png = [&b"\x89PNG\r\n\x1a\n"[..], &[9; 300]].concat();
    let url = server.add_picture(&cast, &jpeg).unwrap();
    assert!(port_of(&server).is_some(), "listening for it");
    assert_eq!(url, format!("{}beside1.jpg", cast.state.base()));
    assert_eq!(server.add_picture(&cast, &jpeg).unwrap(), url, "once");
    let other = server.add_picture(&cast, &png).unwrap();
    assert_eq!(other, format!("{}beside2.png", cast.state.base()));
    for (url, picture, mime) in [(&url, &jpeg, "image/jpeg"), (&other, &png, "image/png")] {
        let reply = crate::tests::get_from(&cast, url);
        assert_eq!(reply.status, 200);
        assert_eq!(&reply.body, picture);
        assert_eq!(reply.header("Content-Type"), Some(mime));
        let mode = reply.header("transferMode.dlna.org");
        assert_eq!(mode, Some("Interactive"));
    }

    for neither in [&b"GIF89a"[..], b"<svg/>", b""] {
        assert!(server.add_picture(&cast, neither).is_err(), "{neither:?}");
    }
    server.remove(&cast);
    assert_eq!(port_of(&server), None, "gone with its cast");
    assert!(server.add_picture(&cast, &png).is_err(), "not served");
}

/// Nothing but the files given is reached beside a cast: no other name,
/// nor a path out of its token.
#[test]
fn nothing_but_the_files_given_is_reached_beside_a_cast() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = server
        .add(
            CastRequest::new(Source::File(fixture()), Profile::player()),
            SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        )
        .unwrap();
    let SubtitleSource::File { path, .. } = srt() else {
        unreachable!()
    };
    let url = server.add_beside(&cast, &path).unwrap();
    for name in [
        "../clip.srt",
        "beside1.srt/../clip.srt",
        "%2e%2e/clip.srt",
        "..%2fclip.srt",
        "clip.srt",
        "beside2.srt",
        "beside1.SRT",
        "beside1",
        "beside1.srt/",
        "/beside1.srt",
        "subs.srt",
    ] {
        let asked = crate::tests::sibling(&url, name);
        assert_eq!(crate::tests::get_from(&cast, &asked).status, 404, "{name}");
    }
    assert_eq!(crate::tests::get_from(&cast, &url).status, 200);
}

/// A VobSub `.idx` beside the media takes its `.sub` with it, under the
/// same name, as a player looks for one beside the other.
#[test]
fn a_vobsub_index_takes_its_pictures_with_it() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = server
        .add(
            CastRequest::new(Source::File(fixture()), Profile::player()),
            SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        )
        .unwrap();
    let folder = std::env::temp_dir().join(format!("vobsub-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (idx, sub, lone) = (
        folder.join("Film.idx"),
        folder.join("Film.sub"),
        folder.join("Lone.idx"),
    );
    std::fs::write(&idx, b"# VobSub index file, v7").unwrap();
    std::fs::write(&sub, [0, 0, 1, 0xba]).unwrap();
    std::fs::write(&lone, b"# VobSub index file, v7").unwrap();

    let url = server.add_beside(&cast, &idx).unwrap();
    assert!(url.ends_with("/beside1.idx"), "{url}");
    let pictures = crate::tests::get_from(&cast, &crate::tests::sibling(&url, "beside1.sub"));
    assert_eq!(pictures.status, 200);
    assert_eq!(pictures.body, [0, 0, 1, 0xba]);

    let alone = server.add_beside(&cast, &lone).unwrap();
    assert!(alone.ends_with("/beside2.idx"), "{alone}");
    let none = crate::tests::get_from(&cast, &crate::tests::sibling(&url, "beside2.sub"));
    assert_eq!(none.status, 404);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A server on this computer, a cast by it of `path` to another Plays, and
/// the certificate that Plays is told.
fn to_a_player(path: PathBuf) -> (Server, Cast, String) {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let cast = server
        .add(
            CastRequest::new(Source::File(path), Profile::player()),
            SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        )
        .unwrap();
    let certificate = cast.certificate_of(&cast.url()).unwrap().to_owned();
    (server, cast, certificate)
}

/// The packets of what's at `url`, as another Plays opens it: told
/// `certificate`, if it is.
fn played(url: &str, certificate: Option<&str>) -> Result<usize, ffmpeg_next::Error> {
    crate::init();
    let _told = certificate.map(|told| ffmpeg_safe::Pinned::new(url, told));
    let mut input = ffmpeg_safe::input_stream(url, || false)?;
    Ok(input.packets().count())
}

/// Another Plays plays a file over TLS, told the certificate, and seeks in
/// it, which takes a connection of its own.
#[test]
fn a_player_plays_and_seeks_over_tls() {
    let (_server, cast, certificate) = to_a_player(fixture());
    let url = cast.url();
    assert!(url.starts_with("https://127.0.0.1:"), "{url}");
    let all = ffmpeg_safe::input_file(&fixture())
        .unwrap()
        .packets()
        .count();
    assert_eq!(played(&url, Some(&certificate)), Ok(all));

    let _told = ffmpeg_safe::Pinned::new(&url, certificate);
    let mut input = ffmpeg_safe::input_stream(&url, || false).unwrap();
    assert_eq!(input.packets().count(), all);
    input.seek(0, ..).unwrap();
    assert_eq!(input.packets().count(), all, "again from its start");
}

/// Over IPv6 too, whose address its URL has in brackets.
#[test]
fn a_player_plays_over_tls_at_an_ipv6_address() {
    let here = SocketAddr::from((Ipv6Addr::LOCALHOST, 0));
    let server = Server::on(here);
    let request = CastRequest::new(Source::File(fixture()), Profile::player());
    let cast = server.add(request, here).unwrap();
    let url = cast.url();
    assert!(url.starts_with("https://[::1]:"), "{url}");
    let certificate = cast.certificate_of(&url);
    assert!(certificate.is_some());
    assert!(matches!(played(&url, certificate), Ok(1..)));
    assert!(played(&url, None).is_err());
}

/// It plays from no other server: not where it's told another certificate,
/// for the same address too, nor told none, as no authority signed it.
#[test]
fn a_player_plays_only_from_the_server_it_was_told() {
    let (_server, cast, _) = to_a_player(fixture());
    let (_other, _, others) = to_a_player(fixture());
    assert!(played(&cast.url(), Some(&others)).is_err());
    assert!(played(&cast.url(), None).is_err());
    assert!(played(&cast.url(), Some("no certificate")).is_err());
}

/// What a player is sent is never sent in the clear: a plain request for
/// it, or for a file beside it, is answered as one for nothing is.
#[test]
fn a_players_cast_isnt_sent_without_tls() {
    let (server, cast, _) = to_a_player(fixture());
    let SubtitleSource::File { path, .. } = srt() else {
        unreachable!()
    };
    let beside = server.add_beside(&cast, &path).unwrap();
    for url in [cast.url(), beside] {
        assert_eq!(crate::tests::get_from(&cast, &url).status, 200, "{url}");
        let plain = crate::tests::get(&url.replacen("https", "http", 1));
        assert_eq!(plain.status, 404, "{url}");
        assert!(plain.body.is_empty(), "{url}");
    }
}

/// A TV gets plain HTTP, and is told of no certificate, on the port where
/// another Plays gets TLS: whichever is cast to first.
#[test]
fn a_tv_gets_plain_http_beside_a_player() {
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    for player_first in [true, false] {
        let server = Server::segmented(here, 1.0);
        let to = |profile| {
            let request = CastRequest::new(Source::File(fixture()), profile);
            server.add(request, here).unwrap()
        };
        let mut casts: Vec<Cast> = [player_first, !player_first]
            .map(|player| match player {
                true => to(Profile::player()),
                false => to(Profile::default()),
            })
            .into();
        if player_first {
            casts.reverse();
        }
        let port = port_of(&server).unwrap();
        let (tv, player) = (casts[0].url(), casts[1].url());
        assert!(tv.starts_with(&format!("http://127.0.0.1:{port}/")), "{tv}");
        assert!(
            player.starts_with(&format!("https://127.0.0.1:{port}/")),
            "{player}"
        );
        assert_eq!(casts[0].certificate_of(&tv), None);
        let file = std::fs::read(fixture()).unwrap();
        assert_eq!(crate::tests::get(&tv).body, file);
        assert_eq!(crate::tests::get_from(&casts[1], &player).body, file);
    }
}

/// A stream a player fetches itself has no certificate of ours, though
/// what's beside it does, the same one after listening stopped and began
/// again.
#[test]
fn a_streams_own_url_has_no_certificate_and_whats_beside_it_does() {
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let stream = Source::Stream {
        url: crate::tests::streamed("clip.mp4"),
        live: false,
    };
    let cast = server
        .add(CastRequest::new(stream, Profile::player()), here)
        .unwrap();
    assert_eq!(cast.certificate_of(&cast.url()), None);
    let beside = server.add_picture(&cast, b"\x89PNG\r\n\x1a\n").unwrap();
    let told = cast.certificate_of(&beside).unwrap();
    assert_eq!(crate::tests::get_from(&cast, &beside).status, 200);
    assert_eq!(cast.certificate_of("https://example.com/a.mp4"), None);
    assert!(told.starts_with("-----BEGIN CERTIFICATE-----"));
}

/// What a player opens names files of this computer in vain: the
/// certificate is read from a file, and a playlist's segments aren't.
#[test]
fn what_a_player_is_sent_reaches_no_files() {
    let folder = std::env::temp_dir().join(format!("names-files-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let (list, segment) = (folder.join("list.m3u8"), folder.join("segment.ts"));
    let server = Server::segmented((Ipv4Addr::LOCALHOST, 0).into(), 1.0);
    let made = streamed(&server);
    std::fs::write(&segment, crate::tests::get(&made.url()).body).unwrap();
    let text = format!(
        "#EXTM3U\n#EXT-X-TARGETDURATION:10\n#EXTINF:10,\nfile://{}\n#EXT-X-ENDLIST\n",
        segment.display()
    );
    std::fs::write(&list, text).unwrap();
    // As a file on this computer, it plays: what it names is there.
    let here = ffmpeg_safe::input_file(&list).unwrap().packets().count();
    assert!(here > 0);

    let (_server, cast, certificate) = to_a_player(list);
    let sent = played(&cast.url(), Some(&certificate));
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(matches!(sent, Err(_) | Ok(0)), "{sent:?}");
}
