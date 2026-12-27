//! What the crate's tests share: a client of a fake server, a session on
//! its zone, and something to play.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use network::events::Receiver;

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

/// The tokens a client was given to keep.
pub(crate) type Tokens = Arc<Mutex<Vec<String>>>;

/// A client of `fake`, known by `token`, its time standing still but for a
/// step of the clock.
pub(crate) fn client_of(fake: &FakeServer, token: Option<&str>) -> (Client, Clock, Tokens) {
    let clock = Clock::stepped(Instant::now());
    let tokens = Tokens::default();
    let kept = Arc::clone(&tokens);
    let client = Client::start_with_clock(
        fake.server(),
        extension(),
        token.map(str::to_owned),
        move |token| kept.lock().unwrap().push(token.to_owned()),
        clock.clone(),
    );
    (client.expect("a client's thread"), clock, tokens)
}

/// A client `fake` has let in, told its zones.
pub(crate) fn let_in(fake: &FakeServer) -> (Client, Clock) {
    let (client, clock, _) = client_of(fake, None);
    client
        .wait_until_enabled(Duration::from_secs(3600))
        .unwrap();
    // It asked for the zones by then: they're there once what it asks
    // next is answered.
    let refused = client.start_session("no such zone");
    assert!(matches!(refused, Err(Error::Refused { .. })));
    (client, clock)
}

/// A session on `fake`'s zone.
pub(crate) fn on(fake: &FakeServer) -> (Session, Receiver<Event>) {
    let (client, _) = let_in(fake);
    client
        .start_session(ZONE)
        .expect("a session on the fake's zone")
}

#[test]
fn a_song_plays_from_a_server_found_to_its_end() {
    let fake = FakeServer::enabled();
    let clock = Clock::stepped(Instant::now());
    let (browser, mut found) = Browser::start_at(fake.queried_at(), clock).unwrap();
    let Some(Found::Added(server)) = network::events::wait(&mut found) else {
        panic!("the fake wasn't found");
    };
    assert_eq!(browser.servers(), std::slice::from_ref(&server));
    let client = Client::start(server, extension(), None, |_| {}).unwrap();
    client
        .wait_until_enabled(Duration::from_secs(3600))
        .unwrap();
    let (session, mut events) = client.start_session(ZONE).unwrap();
    session.play(&song("http://here/song.flac"), 0.0).unwrap();
    assert!(fake.wait_for(|state| state.playing.is_some()));
    fake.report_playing();
    fake.report_position(60);
    fake.finish("EndedNaturally");
    let ended = network::events::wait_for(
        &mut events,
        |event| matches!(event, Event::Status(status) if status.state == State::Ended),
    );
    let Some(Event::Status(status)) = ended else {
        panic!("it never ended");
    };
    assert_eq!(status.position, 60.0);
}
