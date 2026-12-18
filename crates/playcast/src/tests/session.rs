use airplay::receiver::{Paired, Received};

use super::*;

fn told(session: &mut Session, told: Told) {
    session.heard(&Heard::Told(told));
}

fn queue(session: &mut Session, uuid: &str, url: &str, start: f64) {
    told(
        session,
        Told::Queue {
            uuid: uuid.into(),
            url: url.into(),
            start,
        },
    );
}

fn setup(said: &[(&str, &str)]) -> Heard {
    let mut body = plist::Dictionary::new();
    for (key, value) in said {
        body.insert((*key).into(), (*value).into());
    }
    let mut bytes = Vec::new();
    Value::Dictionary(body)
        .to_writer_binary(&mut bytes)
        .unwrap();
    Heard::Request(Received {
        method: "SETUP".into(),
        uri: "rtsp://192.0.2.1/1".into(),
        headers: Vec::new(),
        body: bytes,
        sealed: true,
    })
}

fn url(session: &Session) -> Option<&str> {
    session.playing().map(|item| item.url.as_str())
}

/// The PIN shows while a sender pairs, and goes once it's paired.
#[test]
fn the_pin_shows_while_a_sender_pairs() {
    let mut session = Session::default();
    session.heard(&Heard::Connected);
    session.heard(&Heard::ShowPin("1234".into()));
    assert_eq!(session.pin.as_deref(), Some("1234"));
    session.heard(&Heard::Paired(Paired {
        id: "Plays".into(),
        key: [0; 32],
    }));
    assert_eq!(session.pin, None);
}

/// A sender that gives up pairing leaves with the PIN; one closing a
/// connection while another stays open doesn't take it.
#[test]
fn the_pin_goes_with_the_last_connection() {
    let mut session = Session::default();
    session.heard(&Heard::Connected);
    session.heard(&Heard::Connected);
    session.heard(&Heard::ShowPin("0042".into()));
    session.heard(&Heard::Closed);
    assert_eq!(session.pin.as_deref(), Some("0042"));
    assert_eq!(session.connections, 1);
    session.heard(&Heard::Closed);
    assert_eq!(session.pin, None);
    session.heard(&Heard::Closed);
    assert_eq!(session.connections, 0, "never fewer than none");
}

#[test]
fn a_session_says_who_its_sender_is_till_it_ends() {
    let mut session = Session::default();
    session.heard(&setup(&[
        ("name", "Plays"),
        ("deviceID", "02:11:22:33:44:55"),
    ]));
    assert_eq!(session.sender.as_deref(), Some("Plays (02:11:22:33:44:55)"));
    session.heard(&setup(&[("deviceID", "02:00:00:00:00:00")]));
    assert_eq!(
        session.sender.as_deref(),
        Some("Plays (02:11:22:33:44:55)"),
        "a stream set up, which names no one"
    );
    session.heard(&Heard::EventsClosed);
    assert_eq!(session.sender, None);
    session.heard(&setup(&[("name", "iPhone")]));
    assert_eq!(session.sender.as_deref(), Some("iPhone"));
}

/// What `/play` says plays, from where and at what rate, in place of what
/// played.
#[test]
fn what_play_says_plays_in_place_of_what_did() {
    let mut session = Session::default();
    queue(&mut session, "a", "http://a", 0.0);
    let play = |url: &str, start| Told::Play {
        url: url.into(),
        start,
        rate: 1.0,
    };
    told(&mut session, play("http://b", Start::Share(0.25)));
    assert_eq!(session.queue.len(), 1);
    assert_eq!(url(&session), Some("http://b"));
    assert_eq!(session.playing().unwrap().position, Start::Share(0.25));
    assert_eq!(session.rate, 1.0);
    told(&mut session, Told::Rate(0.0));
    assert_eq!(session.rate, 0.0);
    told(&mut session, Told::Stop);
    assert_eq!(url(&session), None);
}

/// On the queue, the first plays; taken off, the next does; a seek moves
/// only the one playing.
#[test]
fn the_first_queued_plays_and_a_seek_moves_it_alone() {
    let mut session = Session::default();
    queue(&mut session, "a", "http://a", 5.0);
    told(&mut session, Told::Rate(1.0));
    queue(&mut session, "b", "http://b", 0.0);
    assert_eq!(url(&session), Some("http://a"));
    assert_eq!(session.rate, 1.0, "the next queued sets no rate");
    let seek = |item: &str, to| Told::Seek {
        item: Some(item.into()),
        to,
    };
    told(&mut session, seek("b", 30.0));
    assert_eq!(session.playing().unwrap().position, Start::Seconds(5.0));
    told(&mut session, seek("a", 30.0));
    assert_eq!(session.playing().unwrap().position, Start::Seconds(30.0));
    told(
        &mut session,
        Told::Seek {
            item: None,
            to: 7.0,
        },
    );
    assert_eq!(session.playing().unwrap().position, Start::Seconds(7.0));

    told(&mut session, Told::Unqueue { uuid: None });
    assert_eq!(session.queue.len(), 2, "naming none takes none");
    told(
        &mut session,
        Told::Unqueue {
            uuid: Some("a".into()),
        },
    );
    assert_eq!(url(&session), Some("http://b"));
    assert_eq!(session.playing().unwrap().position, Start::Seconds(0.0));
    told(
        &mut session,
        Told::Unqueue {
            uuid: Some("b".into()),
        },
    );
    assert_eq!(url(&session), None);
    queue(&mut session, "c", "http://c", 0.0);
    assert_eq!(
        session.rate, 0.0,
        "a new queue is still till it's set a rate"
    );
}

/// Changed from another thread, it nudges the window, and says how it is.
#[test]
fn a_change_nudges_the_window() {
    let (nudge, mut nudged) = futures::channel::mpsc::unbounded();
    let shown = Shown::new(Session::default(), nudge);
    assert!(nudged.try_recv().is_err(), "nothing yet");
    let changing = Arc::clone(&shown);
    std::thread::spawn(move || changing.change(|session| session.rate = 2.0))
        .join()
        .unwrap();
    assert_eq!(nudged.try_recv().ok(), Some(()));
    assert_eq!(shown.get().rate, 2.0);
    drop(nudged);
    shown.change(|session| session.rate = 1.0);
    assert_eq!(shown.get().rate, 1.0, "changed once the window is gone too");
}
