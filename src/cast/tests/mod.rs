use std::cell::RefCell;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::rc::Rc;

use super::*;
use crate::testing::fixture;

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

/// A link's stream server for this computer's fake devices, its casts in
/// `served`.
pub(super) fn server_of(served: &Arc<Mutex<Served>>) -> Server {
    let served = Arc::clone(served);
    let here = SocketAddr::from(([127, 0, 0, 1], 0));
    Server::on(here, move |work| work(&mut served.lock()))
}

/// Each link gets a server of its own, all with their casts in the app's
/// table, and none listens until a cast needs it.
#[test]
fn each_link_has_a_server_which_doesnt_listen_until_a_cast_needs_it() {
    let casting = Casting::local(Vec::new());
    let [mut first, mut second] = [casting.server(), casting.server()];
    assert_eq!((first.listening(), second.listening()), (vec![], vec![]));
    let here = SocketAddr::from(([127, 0, 0, 1], 0));
    let clip = || {
        let clip = stream_server::Source::File(fixture("clip.mp4"));
        stream_server::CastRequest::new(clip, stream_server::Profile::default())
    };
    first.add(clip(), here).unwrap();
    assert_eq!(first.listening().len(), 1);
    assert_eq!(second.listening(), []);
    second.add(clip(), here).unwrap();
    assert_ne!(first.listening(), second.listening());
    assert_eq!(casting.served.lock().load().casts, 2);
    drop(first);
    assert_eq!(casting.served.lock().load().casts, 1);
}

/// A device shows once its target rings, a moment after: nothing asks for
/// it before, however long that is.
#[gpui::test]
fn devices_are_listed_as_their_target_rings(cx: &mut gpui::TestAppContext) {
    let (_, mut cx) = crate::testing::start(cx);
    let network = fake::FakeTarget::default();
    let bells = Rc::new(RefCell::new(None));
    let start = {
        let (network, bells) = (network.clone(), Rc::clone(&bells));
        move |bell| {
            bells.replace(Some(bell));
            Ok(Arc::new(network.clone()) as Arc<dyn Target>)
        }
    };
    cx.update(|_, cx| {
        cx.set_global(Casting::new(vec![Looker::new(Protocol::Fake, start)]));
        Casting::watch(cx);
    });
    let bell = bells.take().expect("looking");
    let mut after = |time: Duration| -> Vec<String> {
        cx.run_until_parked();
        cx.executor().advance_clock(time);
        cx.run_until_parked();
        cx.update(|_, cx| {
            let devices = Casting::devices(cx).iter();
            devices.map(|device| device.name.clone()).collect()
        })
    };

    let den = network.add("Den", Shows::Video);
    let day = Duration::from_secs(24 * 60 * 60);
    assert!(after(day).is_empty(), "it didn't ring");
    bell.ring();
    assert_eq!(after(DEVICES_SETTLE), ["Den"]);

    // Those found together show together.
    for name in ["Attic", "Kitchen"] {
        network.add(name, Shows::Sound);
        bell.ring();
    }
    assert_eq!(after(DEVICES_SETTLE / 2), ["Den"]);
    assert_eq!(after(DEVICES_SETTLE), ["Attic", "Den", "Kitchen"]);

    network.remove(&den);
    bell.ring();
    assert_eq!(after(DEVICES_SETTLE), ["Attic", "Kitchen"]);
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

/// What `url` serves over TLS, its server proven with `certificate`, as
/// another Plays fetches it.
pub(super) fn get_proven(url: &str, certificate: Option<&str>) -> Vec<u8> {
    assert!(certificate.is_some(), "a certificate");
    let fetched = media::decoder::fetch_small(url, certificate, 16 << 20).unwrap();
    fetched.expect("a small file").body
}

/// The stream server opens what it casts as Plays opens what it plays: a
/// playlist on disk that lists only a version on the network is refused
/// for it, not left for FFmpeg to open.
#[test]
fn the_stream_server_reads_an_hls_playlist_as_plays_does() {
    let folder = media::testing::test_folder("cast hls beyond reach");
    std::fs::create_dir_all(&folder).unwrap();
    let master = folder.join("master.m3u8");
    let listed = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=1000\nhttp://127.0.0.1:9/v.m3u8\n";
    std::fs::write(&master, listed).unwrap();
    let casting = Casting::local(Vec::new());
    let source = stream_server::Source::File(master);
    let request = stream_server::CastRequest::new(source, stream_server::Profile::default());
    let here = SocketAddr::from(([127, 0, 0, 1], 0));
    let refused = casting.server().add(request, here).map(|cast| cast.url());
    let Err(stream_server::Error::Source(why)) = refused else {
        panic!("{refused:?}")
    };
    assert!(
        why.contains("lists no version Plays reaches from it"),
        "{why}"
    );
}

#[path = "mod_samples.rs"]
mod samples;
