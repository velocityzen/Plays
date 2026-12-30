//! What the crate's tests share: a client of a fake server, a session on
//! its zone, and something to play.

use std::time::{Duration, Instant};

use network::events::{Receiver, wait, wait_for};

use crate::fake::{FakeServer, ZONE};
use crate::*;

pub(crate) fn extension() -> Extension {
    Extension {
        id: "com.example.test".into(),
        name: "Test".into(),
        version: "1.0".into(),
        publisher: "Example".into(),
    }
}

/// A song at `url`.
pub(crate) fn song(url: &str) -> Media {
    Media {
        url: url.into(),
        title: "Song".into(),
        artist: Some("Artist".into()),
        album: Some("Album".into()),
        cover: None,
    }
}

/// A client of `fake`, known by `token`, its time standing still but for a
/// step of the clock.
pub(crate) fn client_of(
    fake: &FakeServer,
    token: Option<&str>,
) -> (Client, Receiver<ClientEvent>, Clock) {
    let clock = Clock::stepped(Instant::now());
    let started = Client::start_with_clock(
        fake.server(),
        extension(),
        token.map(str::to_owned),
        clock.clone(),
    );
    let (client, events) = started.expect("a client's thread");
    (client, events, clock)
}

/// The zones a client is told as it's enabled next, waited for.
pub(crate) fn enabled(events: &mut Receiver<ClientEvent>) -> Vec<Zone> {
    let is_enabled = |event: &_| matches!(event, ClientEvent::Standing(Standing::Enabled(_)));
    match wait_for(events, is_enabled) {
        Some(ClientEvent::Standing(Standing::Enabled(zones))) => zones,
        other => panic!("not enabled: {other:?}"),
    }
}

/// A client `fake` has let in, told its zones.
pub(crate) fn let_in(fake: &FakeServer) -> (Client, Receiver<ClientEvent>, Clock) {
    let (client, mut events, clock) = client_of(fake, None);
    enabled(&mut events);
    (client, events, clock)
}

/// A session on `fake`'s zone.
pub(crate) fn on(fake: &FakeServer) -> Session {
    let (client, ..) = let_in(fake);
    client
        .start_session(ZONE)
        .expect("a session on the fake's zone")
}

#[test]
fn a_song_plays_from_a_server_found_to_its_end() {
    let fake = FakeServer::enabled();
    let clock = Clock::stepped(Instant::now());
    let (_browser, mut found) = Browser::start_at(fake.queried_at(), clock).unwrap();
    let Some(Found::Added(server)) = wait(&mut found) else {
        panic!("the fake wasn't found");
    };
    let (client, _events) = Client::start(server, extension(), None).unwrap();
    client
        .wait_until_enabled(Duration::from_secs(3600))
        .unwrap();
    let mut session = client.start_session(ZONE).unwrap();
    session.play(&song("http://here/song.flac"), 0.0).unwrap();
    assert!(fake.wait_for(|state| state.playing.is_some()));
    fake.report_playing();
    fake.report_position(60);
    fake.finish("EndedNaturally");
    let ended = wait_for(
        &mut session,
        |event| matches!(event, Event::Status(status) if status.state == State::Ended),
    );
    let Some(Event::Status(status)) = ended else {
        panic!("it never ended");
    };
    assert_eq!(status.position, 60.0);
}
