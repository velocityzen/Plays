use std::io::Read;
use std::sync::mpsc;

use super::*;
use crate::{AudioStream, Sender};

/// Ask for `GET /info` on a connection of its own, as one that isn't
/// paired may.
fn ask_info(fake: &FakeReceiver) -> TcpStream {
    let mut stream = TcpStream::connect(fake.address).unwrap();
    stream
        .write_all(b"GET /info HTTP/1.1\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    stream
}

/// A wait for its state is woken as another thread changes it.
#[test]
fn a_wait_for_its_state_is_woken_as_it_changes() {
    let fake = FakeReceiver::start(Kind::Speaker);
    let (go, going) = mpsc::channel();
    let changing = &fake;
    std::thread::scope(|scope| {
        scope.spawn(move || {
            going.recv().unwrap();
            changing.state().pin_shown = true;
        });
        go.send(()).unwrap();
        assert!(fake.wait_for(|state| state.pin_shown));
    });
}

/// An answer held is sent once it's let go of.
#[test]
fn an_answer_held_comes_once_let_go_of() {
    let fake = FakeReceiver::start(Kind::Speaker);
    fake.state().held = Some("/info");
    let mut stream = ask_info(&fake);
    fake.wait_for(|state| !state.requests("GET", "/info").is_empty());
    fake.state().held = None;
    let answer = Reader::default().read(&mut stream).unwrap().unwrap();
    assert_eq!(answer.status(), 404);
}

/// An answer held when it goes away isn't sent: the connection closes,
/// and what served it ends.
#[test]
fn an_answer_held_as_it_goes_away_isnt_sent() {
    let fake = FakeReceiver::start(Kind::Speaker);
    fake.state().held = Some("/info");
    let mut stream = ask_info(&fake);
    fake.wait_for(|state| !state.requests("GET", "/info").is_empty());
    fake.go_away();
    assert_eq!(stream.read(&mut [0; 64]).unwrap(), 0, "closed, unanswered");
    assert!(fake.wait_for(|state| state.closed == state.connections));
}

/// Going away wakes every thread of its waiting on what comes: for a
/// connection, or for sound.
#[test]
fn going_away_wakes_every_thread_waiting_on_what_comes() {
    let fake = FakeReceiver::start(Kind::Speaker);
    let (stream, _events) =
        AudioStream::connect(&fake.device(), None, &Sender::new("Plays test")).unwrap();
    // Its listener, and the sockets sound and control packets come to: the
    // event listener's done once the sender's on it.
    fake.shared.waiting.wait_until(|waiting| waiting.len() == 3);
    fake.go_away();
    fake.shared.waiting.wait_until(Vec::is_empty);
    stream.stop();
}
