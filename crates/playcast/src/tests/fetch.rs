use std::net::{Ipv4Addr, TcpListener};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::*;
use crate::testing::{Answer, Sent, Served};

/// All of what `body` gives, a piece at a time.
fn all_of(body: &mut Body) -> Vec<u8> {
    let mut all = Vec::new();
    loop {
        let piece = body.piece().unwrap();
        assert!(piece.len() <= PIECE);
        if piece.is_empty() {
            return all;
        }
        all.extend(piece);
    }
}

/// What's asked whole says how long it is; a range asked is that range,
/// of the whole it says.
#[test]
fn a_file_comes_whole_or_in_the_range_asked() {
    let served = Served::start();
    let bytes: Vec<u8> = (0..100_000u32).map(|n| n as u8).collect();
    served.answer(
        "film.mp4",
        Answer {
            body: Arc::new(bytes.clone()),
            ..Answer::media(0)
        },
    );
    let client = Client::default();
    let mut whole = client.open(&served.url("film.mp4"), None).unwrap();
    assert_eq!(whole.whole, Some(100_000));
    assert!(whole.ranged);
    assert_eq!(whole.kind.as_deref(), Some("video/mp4"));
    assert_eq!(all_of(&mut whole), bytes);

    let mut range = client
        .open(&served.url("film.mp4"), Some((1_000, Some(1_999))))
        .unwrap();
    assert_eq!(range.whole, Some(100_000), "of the whole");
    assert_eq!(all_of(&mut range), bytes[1_000..2_000]);
    let mut rest = client
        .open(&served.url("film.mp4"), Some((99_000, None)))
        .unwrap();
    assert_eq!(all_of(&mut rest), bytes[99_000..]);
    let asked: Vec<_> = served.asked().into_iter().map(|(_, range)| range).collect();
    assert_eq!(
        asked,
        [
            None,
            Some("bytes=1000-1999".to_owned()),
            Some("bytes=99000-".to_owned())
        ]
    );
}

/// A stream says no length, takes no ranges, and comes till it's closed.
#[test]
fn a_stream_comes_till_it_ends() {
    let served = Served::start();
    served.answer(
        "live.ts",
        Answer {
            ranged: false,
            ..Answer::media(50_000)
        },
    );
    let mut stream = Client::default()
        .open(&served.url("live.ts"), None)
        .unwrap();
    assert_eq!(stream.whole, None);
    assert!(!stream.ranged);
    assert_eq!(all_of(&mut stream).len(), 50_000);
}

/// What's not there fails for good; what the server can't give now, or a
/// server that's not there, may come if it's fetched again.
#[test]
fn what_fails_for_good_is_what_is_not_there() {
    let served = Served::start();
    served.answer("busy.m4s", Answer::status(503));
    let client = Client::default();
    let missing = client.open(&served.url("gone.m4s"), None).err().unwrap();
    assert_eq!(missing, Error::Status(404));
    assert!(missing.is_permanent());
    let busy = client.open(&served.url("busy.m4s"), None).err().unwrap();
    assert_eq!(busy, Error::Status(503));
    assert!(!busy.is_permanent());
    let closed = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = closed.local_addr().unwrap();
    drop(closed);
    let url = Url::parse(&format!("http://{address}/video.m3u8")).unwrap();
    let unreachable = client.open(&url, None).err().unwrap();
    assert!(matches!(unreachable, Error::Failed(_)), "{unreachable:?}");
    assert!(!unreachable.is_permanent());
    assert!(Error::Unreadable("not a playlist".into()).is_permanent());
}

#[test]
fn a_fetch_is_named_by_its_file_and_measured_by_its_time() {
    let url = |text: &str| Url::parse(text).unwrap();
    assert_eq!(
        name(&url("http://192.0.2.1:8080/cast/7/1/12.m4s?at=3")),
        "12.m4s"
    );
    assert_eq!(
        name(&url("http://192.0.2.1:8080/")),
        "http://192.0.2.1:8080/"
    );
    let fetched = |took| Fetched {
        name: "12.m4s".into(),
        version: Some(1),
        bytes: 1_500_000,
        started: Instant::now(),
        took,
        failed: None,
    };
    assert_eq!(
        fetched(Duration::from_secs(2)).throughput(),
        Some(6_000_000.0)
    );
    assert_eq!(fetched(Duration::ZERO).throughput(), None);
}

/// What another Plays sends is fetched over TLS from the server its
/// certificate proves, whole or in ranges, and from no other: not with
/// another's certificate, nor told of none.
#[test]
fn what_another_plays_sends_comes_only_from_the_server_proven() {
    let (sent, other) = (Sent::start(), Sent::start());
    let bytes = std::fs::read(Sent::file()).unwrap();
    let client = Client::with_certificate(&sent.certificate).unwrap();
    assert_eq!(all_of(&mut client.open(&sent.url, None).unwrap()), bytes);
    let mut range = client.open(&sent.url, Some((100, Some(199)))).unwrap();
    assert_eq!(all_of(&mut range), bytes[100..200]);

    for unproven in [
        Client::with_certificate(&other.certificate).unwrap(),
        Client::default(),
    ] {
        match unproven.open(&sent.url, None) {
            Err(Error::Failed(why)) => assert!(why.contains("certificate"), "{why}"),
            Err(other) => panic!("{other:?}"),
            Ok(_) => panic!("fetched from a server not proven"),
        }
    }
}

#[test]
fn what_isnt_a_certificate_proves_nothing() {
    for not_one in ["", "MIIB", "-----BEGIN CERTIFICATE-----\n"] {
        let refused = Client::with_certificate(not_one).err();
        assert!(matches!(refused, Some(Error::Unreadable(_))), "{not_one:?}");
    }
}
