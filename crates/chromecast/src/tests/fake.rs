//! The fake device itself: waiting on its state, counting the
//! connections that end, and going away.

use std::net::TcpStream;
use std::sync::mpsc;
use std::thread;

use network::events::wait;

use super::*;
use crate::proto::MEDIA;
use crate::tests::{casting, ended};
use crate::{Ended, Event, IdleReason, Session};

/// It counts each connection it had once it's ended, and not before.
#[test]
fn it_counts_each_connection_it_had_once_its_ended() {
    let (fake, session, _events) = casting();
    assert_eq!(fake.state().ended, 0, "not while it's up");
    drop(session);
    assert!(fake.wait_for(|state| state.ended == 1));
}

/// A wait on its state looks at it again each time another thread
/// changes it, and ends once it's so, not before.
#[test]
fn a_wait_on_its_state_ends_once_another_thread_changes_it_so() {
    let fake = Arc::new(FakeDevice::start(Kind::Tv));
    let (saw, seen) = mpsc::channel();
    let waiting = {
        let fake = Arc::clone(&fake);
        thread::spawn(move || {
            fake.wait_for(|state| {
                saw.send(state.pongs).unwrap();
                state.pongs == 3
            })
        })
    };
    assert_eq!(seen.recv(), Ok(0), "looked at as it was");
    // Each change made once it's looked at the last, and so waits for the
    // next. One woken for nothing looks again at what it saw.
    for pongs in 1..=3 {
        assert!(!waiting.is_finished(), "not so yet");
        fake.state().pongs = pongs;
        assert_eq!(seen.iter().find(|&saw| saw == pongs), Some(pongs));
    }
    assert!(waiting.join().unwrap());
    assert!(seen.recv().is_err(), "looked at no more once so");
}

/// What it does by itself and its word of that are one step: a pause that
/// comes between them waits for the word, and undoes it only after.
#[test]
fn a_pause_that_comes_as_it_finishes_waits_till_that_is_told() {
    let (fake, session, mut events) = casting();
    thread::scope(|scope| {
        fake.receiver.change_and_tell(|| {
            fake.state().finish();
            scope.spawn(|| session.pause().unwrap());
            fake.wait_for(|state| state.received(MEDIA, "PAUSE").len() == 1);
        });
    });
    let mut states = Vec::new();
    while states.last() != Some(&PlayerState::Paused) {
        if let Some(Event::Media(status)) = wait(&mut events) {
            states.push(status.state);
        }
    }
    let finished = PlayerState::Idle(Some(IdleReason::Finished));
    assert!(states.contains(&finished), "{states:?}");
    assert_eq!(fake.state().playing.as_ref().unwrap().state, "PAUSED");
}

/// Gone away, it has woken its listener, which waits for connections for
/// as long as it takes, and closed it, and the connections it had.
#[test]
fn going_away_closes_its_listener_and_its_connections() {
    let fake = FakeDevice::start(Kind::Tv);
    let (session, mut events) = Session::connect(&fake.device(), None).unwrap();
    fake.go_away();
    assert!(
        TcpStream::connect(fake.receiver.address()).is_err(),
        "its listener closed"
    );
    assert_eq!(ended(&mut events), Some(Ended::Gone));
    drop(session);
    // Gone, it goes no further.
    fake.go_away();
}
