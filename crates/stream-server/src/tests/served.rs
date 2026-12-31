use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::sync::{Mutex, mpsc};
use std::thread;

use network::lock;

use super::*;
use crate::testing::nothing_listens_at;
use crate::tests::{fixture, get, get_from, serving, sibling, try_get_proven};
use crate::{CastRequest, Profile, Server, Source, SubtitleSource};

/// This computer, as a device, at `last` of its own addresses.
fn device(last: u8) -> SocketAddr {
    (Ipv4Addr::new(127, 0, 0, last), 0).into()
}

/// The clip for a TV that plays its file.
fn file() -> CastRequest {
    CastRequest::new(Source::File(fixture("clip.mp4")), Profile::default())
}

/// The clip for a TV that takes an MPEG-TS stream, made as it's sent.
fn stream() -> CastRequest {
    let profile = Profile {
        files: Vec::new(),
        hls: None,
        stream: true,
        ..Profile::default()
    };
    CastRequest::new(Source::File(fixture("clip.mp4")), profile)
}

/// The clip's subtitles, from their file.
fn srt() -> SubtitleSource {
    SubtitleSource::File {
        path: fixture("clip.srt"),
        stream: 0,
        encoding: None,
        class: None,
    }
}

/// An app's table, and two servers of it, each at a port of its own.
fn two_servers() -> (Arc<Mutex<Served>>, [Server; 2]) {
    let served = Arc::new(Mutex::new(Served::default()));
    let servers = [(); 2].map(|()| {
        let served = Arc::clone(&served);
        Server::on(device(1), move |work| work(&mut lock(&served)))
    });
    (served, servers)
}

/// The path of `url`, asked for at `port` of this computer.
fn at_port(url: &str, port: u16) -> String {
    let (_, path) = url.split_once("://").unwrap().1.split_once('/').unwrap();
    format!("http://127.0.0.1:{port}/{path}")
}

/// The port `server` listens on, at the one address it does.
fn port_of(server: &Server) -> u16 {
    let [at] = server.listening()[..] else {
        panic!("{:?}", server.listening());
    };
    at.port()
}

/// Two servers with casts in one table at once, as two links have, serve
/// each its own: neither the other's, nor the other's device. One that goes
/// takes its casts with it, and leaves the other's.
#[test]
fn servers_of_one_table_serve_each_its_own_casts() {
    let (served, [mut first, mut second]) = two_servers();
    let to_first = first.add(file(), device(1)).unwrap();
    let to_second = second.add(file(), device(1)).unwrap();
    assert_ne!(port_of(&first), port_of(&second));
    let clip = std::fs::read(fixture("clip.mp4")).unwrap();
    thread::scope(|scope| {
        for cast in [&to_first, &to_second] {
            scope.spawn(|| assert!(get(&cast.url()).body == clip));
        }
    });
    let at_the_others = [
        at_port(&to_first.url(), port_of(&second)),
        at_port(&to_second.url(), port_of(&first)),
    ];
    for url in at_the_others {
        assert_eq!(get(&url).status, 404, "{url}");
    }
    assert_eq!(lock(&served).load().casts, 2);

    // Not the other's to end, nor to serve anything beside.
    first.remove(&to_second);
    assert!(first.add_beside(&to_second, &fixture("clip.srt")).is_err());
    let mut seen = to_second.clone();
    first.set_subtitles(&mut seen, Some(srt())).unwrap();
    assert_eq!(seen.webvtt_url(), None);
    assert_eq!(get(&to_second.url()).status, 200);

    let port = port_of(&first);
    drop(first);
    assert!(nothing_listens_at((Ipv4Addr::LOCALHOST, port).into()));
    let left: Vec<String> = (lock(&served).casts().iter()).map(Cast::url).collect();
    assert_eq!(left, [to_second.url()]);
    assert_eq!(get(&to_second.url()).status, 200);
    second.remove(&to_second);
    assert_eq!(lock(&served).load(), Load::default());
}

/// A device that only the other server casts to isn't let in: its connection
/// closes with nothing answered.
#[test]
fn a_server_lets_in_no_device_of_another_servers_cast() {
    let (_served, [mut first, mut second]) = two_servers();
    let elsewhere = first.add(file(), device(2)).unwrap();
    let _here = second.add(file(), device(1)).unwrap();
    let mut open = TcpStream::connect((Ipv4Addr::LOCALHOST, port_of(&first))).unwrap();
    // Closed as it's taken, whatever it asked for.
    let asked = std::io::Write::write_all(&mut open, b"GET / HTTP/1.1\r\n\r\n");
    let mut answer = Vec::new();
    let read = asked.and_then(|()| std::io::Read::read_to_end(&mut open, &mut answer));
    assert!(read.is_err() || answer.is_empty(), "{answer:?}");
    first.remove(&elsewhere);
}

/// A cast that ends as its device still fetches it: what's sent stops, though
/// nothing reads it, and its connection closes. The thread that ends it holds
/// the table for a moment only, so another device is served meanwhile.
#[test]
fn a_cast_ended_while_its_device_fetches_it_is_over_at_once() {
    let (served, [mut first, mut second]) = two_servers();
    let streamed = first.add(stream(), device(1)).unwrap();
    let other = second.add(file(), device(1)).unwrap();
    let mut open = TcpStream::connect((Ipv4Addr::LOCALHOST, port_of(&first))).unwrap();
    let (_, path) = streamed.url().split_once("//127.0.0.1:").map_or_else(
        || panic!("{}", streamed.url()),
        |(_, rest)| {
            let (port, path) = rest.split_once('/').unwrap();
            (port.to_owned(), path.to_owned())
        },
    );
    let ask = format!("GET /{path} HTTP/1.1\r\n\r\n");
    std::io::Write::write_all(&mut open, ask.as_bytes()).unwrap();
    // Its first bytes are here: it's made, and sent.
    std::io::Read::read_exact(&mut open, &mut [0; 512]).unwrap();
    let made = lock(&served)
        .casts
        .values()
        .find_map(|serving| serving.streams.first().cloned())
        .expect("a stream made");
    assert!(!made.stopped());
    first.remove(&streamed);
    assert!(made.stopped());
    assert_eq!(first.listening(), []);
    assert_eq!(get(&other.url()).status, 200, "the other goes on");
    // What was on its way, and then no more.
    let _ = std::io::Read::read_to_end(&mut open, &mut Vec::new());
    assert_eq!(lock(&served).load().casts, 1);
}

/// Whether each of the ports `ports` is listened at.
fn all_listen(ports: &[u16]) -> bool {
    (ports.iter()).all(|&port| TcpStream::connect((Ipv4Addr::LOCALHOST, port)).is_ok())
}

/// As a server ends casts, and as it goes, it waits for its listeners, which
/// ask for the table to let a device in: it never stops listening as it holds
/// that, where both would wait for good.
#[test]
fn a_server_never_stops_listening_while_it_holds_the_table() {
    let served = Arc::new(Mutex::new(Served::default()));
    let (tell, told) = mpsc::channel();
    let reach = {
        let served = Arc::clone(&served);
        move |work: &mut dyn FnMut(&mut Served)| {
            let mut held = lock(&served);
            let ports: Vec<u16> = (held.casts.values())
                .map(|serving| serving.state.told.port())
                .collect();
            work(&mut held);
            let _ = tell.send((ports.len(), all_listen(&ports)));
        }
    };
    let mut server = Server::on(device(1), reach);
    let cast = server.add(file(), device(1)).unwrap();
    server.remove(&cast);
    assert_eq!(server.listening(), []);
    let _another = server.add(file(), device(1)).unwrap();
    drop(server);
    assert_eq!(lock(&served).load(), Load::default());
    let told: Vec<_> = told.try_iter().collect();
    let with_a_cast = told.iter().filter(|(casts, _)| *casts == 1).count();
    assert!(with_a_cast >= 2, "one ended, and one gone with it");
    assert!(told.iter().all(|(_, listen)| *listen), "{told:?}");
}

/// An app that has no table anymore, as one that quits, has no casts: a new
/// one is refused, with nothing listening for it, and those before are
/// over.
#[test]
fn without_a_table_nothing_is_cast() {
    let served = Arc::new(Mutex::new(Served::default()));
    let reach = {
        let served = Arc::downgrade(&served);
        move |work: &mut dyn FnMut(&mut Served)| {
            if let Some(served) = served.upgrade() {
                work(&mut lock(&served));
            }
        }
    };
    let mut server = Server::on(device(1), reach);
    let cast = server.add(file(), device(1)).unwrap();
    let port = port_of(&server);
    assert_eq!(get(&cast.url()).status, 200);
    drop(served);
    assert!(server.add_beside(&cast, &fixture("clip.srt")).is_err());
    assert_eq!(server.listening(), []);
    assert!(nothing_listens_at((Ipv4Addr::LOCALHOST, port).into()));
    assert!(server.add(file(), device(1)).is_err());
    assert_eq!(server.listening(), []);
    server.remove(&cast);
}

/// Casts at one address share its connections, which count once, and those
/// at another server's add to them.
#[test]
fn the_load_counts_each_connection_once() {
    let (served, [mut first, mut second]) = two_servers();
    for _ in 0..2 {
        first.add(file(), device(1)).unwrap();
    }
    second.add(file(), device(1)).unwrap();
    let _open = [&first, &second].map(|server| {
        let open = TcpStream::connect((Ipv4Addr::LOCALHOST, port_of(server))).unwrap();
        let told: Vec<Arc<Told>> = (lock(&served).casts.values())
            .map(|serving| Arc::clone(&serving.state.told))
            .collect();
        let at = |told: &&Arc<Told>| told.port() == port_of(server);
        told.iter().find(at).unwrap().connections().wait_for(1);
        open
    });
    let load = Load {
        casts: 3,
        connections: 2,
        jobs: 0,
    };
    assert_eq!(lock(&served).load(), load);
}

/// A cast's state in its server's own table: what `work` makes of it.
fn serving_of<T>(served: &Mutex<Served>, work: impl FnOnce(&mut Serving) -> T) -> T {
    work(lock(served).casts.values_mut().next().expect("a cast"))
}

#[test]
fn a_stream_past_the_most_stops_the_oldest_still_made() {
    let (served, [mut server, _]) = two_servers();
    let cast = server.add(stream(), device(1)).unwrap();
    let stopped = |stream: &Arc<job::Stream>| stream.stopped();
    let table = {
        let served = Arc::clone(&served);
        Table::new(move |work| work(&mut lock(&served)))
    };
    let token = lock(&served).casts.keys().next().unwrap().clone();
    let new = || table.new_stream(&token);
    let made: Vec<_> = (0..MAX_STREAMS).map(|_| new()).collect();
    assert!(!made.iter().any(stopped));

    let newer = new();
    assert!(stopped(&made[0]), "the oldest stopped");
    assert!(!made[1..].iter().any(stopped));
    assert!(!stopped(&newer));

    // One that's ended leaves room: the oldest still made goes on.
    drop(newer);
    let newest = new();
    assert!(!made[1..].iter().any(stopped) && !stopped(&newest));

    // Ending the cast stops them all, and any asked for after.
    server.remove(&cast);
    assert!(made[1..].iter().all(stopped) && stopped(&newest));
    assert!(stopped(&new()));
}

#[test]
fn subtitles_switched_from_are_no_longer_read() {
    let (served, [mut server, _]) = two_servers();
    let mut cast = server.add(stream(), device(1)).unwrap();
    assert_eq!(cast.webvtt_url(), None);
    let mut read = |subtitles: Option<SubtitleSource>| {
        server.set_subtitles(&mut cast, subtitles).unwrap();
        let now = serving_of(&served, |serving| serving.subtitles.clone());
        assert_eq!(cast.webvtt_url().is_some(), now.is_some());
        assert_eq!(cast.srt_url().is_some(), now.is_some());
        now
    };
    let first = read(Some(srt())).unwrap();
    let second = read(Some(srt())).unwrap();
    let third = read(Some(srt())).unwrap();
    assert!(first.stopped() && second.stopped(), "those switched from");
    assert!(!third.stopped(), "the one read");
    assert!(read(None).is_none());
    assert!(third.stopped(), "switched off");

    let last = read(Some(srt())).unwrap();
    assert!(!last.stopped());
    server.remove(&cast);
    assert!(last.stopped(), "the cast ended");
    // Given to it after, they're read for nobody.
    server.set_subtitles(&mut cast, Some(srt())).unwrap();
    assert_eq!(cast.webvtt_url(), None, "of a cast that's over");
}

/// Files served beside a cast that ends as its device still knows them are
/// gone with it, though the server serves another cast to that device.
#[test]
fn what_is_beside_a_cast_goes_with_it() {
    let mut server = serving(device(1), 1.0);
    let player = CastRequest::new(Source::File(fixture("clip.mp4")), Profile::player());
    let cast = server.add(player.clone(), device(1)).unwrap();
    let another = server.add(player, device(1)).unwrap();
    let url = server.add_beside(&cast, &fixture("clip.srt")).unwrap();
    assert_eq!(get_from(&cast, &url).status, 200);
    let under_another = sibling(&another.url(), "beside1.srt");
    assert_eq!(get_from(&another, &under_another).status, 404);
    let certificate = cast.certificate_of(&url).unwrap().to_owned();
    server.remove(&cast);
    let gone = try_get_proven(&certificate, &url).unwrap();
    assert_eq!(gone.status, 404);
}

/// Each file beside a cast has a name of its own, and the ones that go
/// together have the same but for the extension; a file served already keeps
/// its name.
#[test]
fn files_beside_a_cast_are_named_in_turn() {
    let (served, [mut server, _]) = two_servers();
    server.add(file(), device(1)).unwrap();
    let add = |name: &str, sub: Option<&str>| {
        let asked = Beside::File(Path::new("/films").join(name));
        let sub = sub.map(|sub| Path::new("/films").join(sub));
        serving_of(&served, |serving| serving.add_beside(asked, sub))
    };
    assert_eq!(add("a.idx", Some("a.sub")), "beside1.idx");
    assert_eq!(add("b.srt", None), "beside2.srt");
    assert_eq!(add("c", None), "beside3");
    assert_eq!(add("a.idx", Some("a.sub")), "beside1.idx", "as before");
    serving_of(&served, |serving| {
        let there = |serving: &Serving, name: &str| serving.beside(name).is_some();
        assert!(there(serving, "beside1.sub") && !there(serving, "beside2.sub"));
        serving.remove_beside("beside3");
        assert!(!there(serving, "beside3") && there(serving, "beside2.srt"));
        serving.remove_beside("beside1.idx");
        assert!(!there(serving, "beside1.idx") && !there(serving, "beside1.sub"));
    });
}
