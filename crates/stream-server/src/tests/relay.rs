use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use super::*;
use crate::tests::{fixture, serving};
use crate::{Cast, CastRequest, Profile, Server, Source};

/// A server that sends this computer, as another Plays, a file of a few
/// chunks beside a cast.
struct Sender {
    server: Server,
    cast: Cast,
    path: PathBuf,
    /// What the file holds.
    file: Vec<u8>,
    url: String,
    /// What the server proves its identity with.
    certificate: String,
}

impl Sender {
    /// The sender for the test `name`.
    fn new(name: &str) -> Self {
        let here = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
        let mut server = serving(here, 1.0);
        let request = CastRequest::new(Source::File(fixture("clip.mp4")), Profile::player());
        let cast = server.add(request, here).unwrap();
        // No chunk is like the one before it.
        let file: Vec<u8> = (0..3 * CHUNK + 5)
            .map(|at| (at ^ (at >> 8)) as u8)
            .collect();
        let path = std::env::temp_dir().join(format!("relay-{name}-{}", std::process::id()));
        std::fs::write(&path, &file).unwrap();
        let url = server.add_beside(&cast, &path).unwrap();
        let certificate = cast.certificate_of(&url).unwrap().to_owned();
        Self {
            server,
            cast,
            path,
            file,
            url,
            certificate,
        }
    }

    /// Its file, passed on.
    fn relay(&self) -> Relay {
        Relay::open(&self.url, &self.certificate, &never()).unwrap()
    }
}

impl Drop for Sender {
    fn drop(&mut self) {
        std::fs::remove_file(&self.path).ok();
    }
}

/// What stops nothing.
fn never() -> Arc<AtomicBool> {
    Arc::default()
}

#[test]
fn the_bytes_asked_for_are_passed_on_as_they_are() {
    let sender = Sender::new("bytes");
    let (relay, file) = (sender.relay(), &sender.file);
    assert_eq!(relay.len(), file.len() as u64);
    let last = file.len() - 1;
    for (from, count) in [
        (0, file.len()),
        (0, 1),
        (last, 1),
        (1_000, CHUNK),
        (1_000, CHUNK + 1),
        (5, 0),
    ] {
        let passed: Vec<Vec<u8>> = relay.bytes(from as u64, count as u64, never()).collect();
        assert!(
            passed
                .iter()
                .all(|chunk| (1..=CHUNK).contains(&chunk.len())),
            "{count} bytes from {from}"
        );
        assert!(
            passed.concat() == file[from..from + count],
            "{count} bytes from {from}"
        );
    }
}

#[test]
fn a_relay_that_is_stopped_fetches_no_more() {
    let sender = Sender::new("stopped");
    let relay = sender.relay();
    let stop = never();
    let mut bytes = relay.bytes(0, relay.len(), Arc::clone(&stop));
    assert_eq!(bytes.next().as_deref(), Some(&sender.file[..CHUNK]));
    stop.store(true, Ordering::Relaxed);
    assert_eq!(bytes.next(), None);
}

/// It opens only what it can pass on: over HTTPS, from the server that has
/// the certificate, while that server has the cast.
#[test]
fn a_stream_that_cannot_be_passed_on_fails() {
    let mut sender = Sender::new("fails");
    let others = Sender::new("fails-other").certificate.clone();
    let (url, certificate) = (sender.url.clone(), sender.certificate.clone());
    let fails = |url: &str, certificate: &str, cancel: bool| {
        let opened = Relay::open(url, certificate, &Arc::new(AtomicBool::new(cancel)));
        matches!(opened, Err(Error::Source(_)))
    };
    assert!(!fails(&url, &certificate, false));
    assert!(fails(&url, &others, false), "another certificate");
    assert!(fails(&url, &certificate, true), "canceled");
    let plain = url.replacen("https", "http", 1);
    assert!(fails(&plain, &certificate, false), "without TLS");

    let relay = sender.relay();
    sender.server.remove(&sender.cast);
    assert!(fails(&url, &certificate, false), "the cast is over");
    assert_eq!(relay.bytes(0, relay.len(), never()).next(), None);
}
