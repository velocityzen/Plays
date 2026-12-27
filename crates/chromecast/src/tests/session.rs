//! A session's own ways with a device: launching the app as it starts,
//! statuses it can't read, and what was loaded before ours.

use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Instant;

use network::clock::Clock;
use network::events::{self, Receiver, wait_for};
use network::sync::Stop;
use serde_json::{Value, json};

use super::{ANSWER, ASK_AGAIN, HEARTBEAT_EVERY, Inner, LAUNCH, MAX_BEFORE, read};
use crate::channel::{Channel, Incoming};
use crate::fake::{FakeDevice, Kind, State};
use crate::proto::{HEARTBEAT, MEDIA, PLATFORM, RECEIVER};
use crate::tests::{casting, ended, film};
use crate::*;

/// Connecting to `fake` on a thread of its own, timed by `clock`, once
/// the fake has been asked to launch the app.
fn connecting(fake: &FakeDevice, clock: &Clock) -> JoinHandle<Result<(Session, Receiver<Event>)>> {
    let (device, clock) = (fake.device(), clock.clone());
    let connecting = thread::spawn(move || Session::connect_with_clock(&device, None, clock));
    assert!(fake.wait_for(|state| !state.received(RECEIVER, "LAUNCH").is_empty()));
    connecting
}

/// How many times it was asked again how the app is.
fn asked(state: &State) -> usize {
    state.received(RECEIVER, "GET_STATUS").len()
}

/// Asked again each time the clock comes round to it while the app
/// starts, waiting on the clock till then, and cast to once it's up. The
/// launch and the heartbeat are all that wait on the session's clock.
#[test]
fn a_device_slow_to_start_the_app_is_asked_till_it_has() {
    let fake = FakeDevice::start(Kind::Tv);
    fake.state().starting = 3;
    let clock = Clock::stepped(Instant::now());
    let connecting = connecting(&fake, &clock);
    for again in 1..=3 {
        clock.until_waiting(2);
        assert_eq!(asked(&fake.state()), again - 1, "not till the clock says");
        assert!(!connecting.is_finished(), "the app isn't up yet");
        clock.step(ASK_AGAIN);
        assert!(fake.wait_for(|state| asked(state) >= again));
    }
    let (session, _events) = connecting.join().unwrap().expect("cast to once it's up");
    assert_eq!(
        asked(&fake.state()),
        3,
        "asked again while it started, and no more"
    );
    session.load(&film(), &Load::default()).expect("it plays");
}

/// Asked again each time the clock comes round to it till the time it
/// has to start the app is up, pinged meanwhile, and given up on then.
#[test]
fn a_device_that_never_starts_the_app_isnt_cast_to() {
    let fake = FakeDevice::start(Kind::Tv);
    fake.state().starting = u32::MAX;
    let clock = Clock::stepped(Instant::now());
    let connecting = connecting(&fake, &clock);
    let times = usize::try_from(LAUNCH.as_millis() / ASK_AGAIN.as_millis()).unwrap();
    for again in 1..times {
        clock.until_waiting(2);
        clock.step(ASK_AGAIN);
        assert!(fake.wait_for(|state| asked(state) >= again));
    }
    // Asked all it was to be by then, it waits for the last time.
    clock.until_waiting(2);
    assert_eq!(asked(&fake.state()), times - 1);
    let beats = (LAUNCH - ASK_AGAIN).as_secs() / HEARTBEAT_EVERY.as_secs();
    let pings = fake.state().received(HEARTBEAT, "PING").len();
    assert_eq!(pings as u64, beats, "pinged while it starts the app");
    assert!(!connecting.is_finished(), "kept to the time it has");
    clock.step(ASK_AGAIN);
    let Err(error) = connecting.join().unwrap() else {
        panic!("cast to an app never up");
    };
    assert!(
        matches!(&error, Error::Timeout(what) if what == "LAUNCH"),
        "{error}"
    );
    assert_eq!(
        asked(&fake.state()),
        times,
        "asked again till the time was up, and no more"
    );
}

fn statuses(statuses: Vec<Value>) -> Value {
    json!({"type": "MEDIA_STATUS", "requestId": 0, "status": statuses})
}

#[test]
fn a_status_it_cant_read_is_passed_over_for_the_rest() {
    let (fake, session, mut events) = casting();
    let ours = fake.state().playing.as_ref().unwrap().media_session;
    let paused = json!({"mediaSessionId": ours, "playerState": "PAUSED", "currentTime": 7});
    fake.say(
        MEDIA,
        &statuses(vec![json!({"playerState": "PLAYING"}), paused]),
    );
    let told = wait_for(
        &mut events,
        |event| matches!(event, Event::Media(status) if status.state == PlayerState::Paused),
    );
    let Some(Event::Media(status)) = told else {
        panic!("the one it reads is told");
    };
    assert_eq!(status.position, 7.0);
    // Nor did the one it can't read end it, by the time it's let go of.
    drop(session);
    assert_eq!(ended(&mut events), None);
}

#[test]
fn what_was_loaded_long_before_ours_is_another_senders() {
    let (fake, session, mut events) = casting();
    let first = fake.state().playing.as_ref().unwrap().media_session;
    // Loaded again once more than it keeps of what it loaded before.
    for _ in 0..=MAX_BEFORE {
        session.load(&film(), &Load::default()).unwrap();
    }
    let playing = |media_session: u64| {
        statuses(vec![
            json!({"mediaSessionId": media_session, "playerState": "PLAYING"}),
        ])
    };
    fake.say(MEDIA, &playing(first + 1));
    // Answered after what it said, so it's taken in by then.
    assert!(
        session.status().is_ok(),
        "one it knows it loaded is passed over"
    );
    fake.say(MEDIA, &playing(first));
    assert_eq!(
        ended(&mut events),
        Some(Ended::Replaced),
        "the first, forgotten, is another sender's"
    );
}

/// A device that proves nothing is known again by the certificate it
/// showed: one that shows it is cast to, and another with its id that shows
/// its own is refused before it's told anything.
#[test]
fn a_device_is_known_again_by_its_certificate() {
    let fake = FakeDevice::start(Kind::Tv);
    let (session, _events) = Session::connect(&fake.device(), None).unwrap();
    let identity = session.identity();
    drop(session);
    let (again, _events) = Session::connect(&fake.device(), Some(identity)).unwrap();
    assert_eq!(again.identity(), identity);

    let posing = FakeDevice::start(Kind::Tv);
    assert_eq!(posing.device().id, fake.device().id);
    refused(&posing, identity);
    let (its_own, _events) = Session::connect(&posing.device(), None).unwrap();
    assert_ne!(its_own.identity(), identity);
}

/// `fake` isn't the device `known`, and is told nothing.
fn refused(fake: &FakeDevice, known: Fingerprint) {
    let refused = Session::connect(&fake.device(), Some(known)).err();
    assert!(
        matches!(refused, Some(Error::CertificateChanged)),
        "{refused:?}"
    );
    assert!(fake.state().received.is_empty());
}

/// A device that proves which it is is known again as it makes another
/// certificate. One that proves it's another, or proves nothing, isn't it.
#[test]
fn a_device_is_known_again_as_it_makes_another_certificate() {
    let fake = FakeDevice::proven(Kind::Tv);
    let (session, _events) = Session::connect(&fake.device(), None).unwrap();
    let identity = session.identity();
    drop((session, fake));

    let renewed = FakeDevice::proven(Kind::Tv);
    let (again, _events) = Session::connect(&renewed.device(), Some(identity)).unwrap();
    assert_eq!(again.identity(), identity);
    drop(again);

    refused(&FakeDevice::start(Kind::Tv), identity);
    refused(&FakeDevice::proven(Kind::Tv), Fingerprint([7; 32]));
}

/// A cast to a device that answers nothing, whose thread waits till it's
/// let on, then does `reads`; the gate, and what the cast tells.
fn held(
    reads: impl FnOnce(&Inner, Incoming) -> Ended + Send + 'static,
) -> (FakeDevice, Arc<Inner>, mpsc::Sender<()>, Receiver<Event>) {
    let fake = FakeDevice::start(Kind::Tv);
    fake.state().silent = true;
    let clock = Clock::system();
    let (channel, incoming, _) =
        Channel::connect_with_clock(&fake.device().addresses, &clock).unwrap();
    let (events, heard) = events::events();
    let inner = Arc::new(Inner {
        channel,
        next_request: 1.into(),
        state: Mutex::default(),
        events,
        heard: Mutex::new(clock.now()),
        clock,
        over: Stop::default(),
    });
    let (gate, open) = mpsc::channel();
    let (reader, over) = (Arc::clone(&inner), Arc::clone(&inner));
    let work = move || {
        let _ = open.recv();
        reads(&reader, incoming)
    };
    let ended = move |ended| over.ended(ended);
    drop(threads::start("reads".into(), work, ended).unwrap());
    (fake, inner, gate, heard)
}

fn status(inner: &Inner) -> Result<Value> {
    let get = json!({"type": "GET_STATUS"});
    inner.request(RECEIVER, PLATFORM, get, ANSWER)
}

/// What a request made before `then` is done comes to, and how the cast
/// ended, as told by the time it hears that it did.
fn asked_before(
    inner: &Inner,
    heard: &mut Receiver<Event>,
    then: impl FnOnce(),
) -> (Result<Value>, Option<Event>) {
    thread::scope(|scope| {
        let asking = scope.spawn(|| (status(inner), heard.try_recv().ok()));
        while inner.state().waiting.is_empty() && !asking.is_finished() {
            thread::yield_now();
        }
        then();
        asking.join().unwrap()
    })
}

/// By the time what waits for an answer hears that the cast is over, how
/// it ended is told: as the device goes, by its word, and by a fault of
/// ours. Asked after, it says so at once, and nothing more is told.
#[test]
fn how_a_cast_ended_is_told_by_the_time_that_it_did_is() {
    let goes = held(read);
    let replaced = held(|_, _| Ended::Replaced);
    let fails = held(|_, _| panic!("a test has it panic"));
    for ((fake, inner, gate, mut heard), why) in [
        (goes, Ended::Gone),
        (replaced, Ended::Replaced),
        (fails, Ended::Gone),
    ] {
        let (answer, told) = asked_before(&inner, &mut heard, || {
            fake.go_away();
            gate.send(()).unwrap();
        });
        assert!(matches!(answer, Err(Error::Ended)), "{why:?}: {answer:?}");
        assert_eq!(told, Some(Event::Ended(why)));
        let after = status(&inner);
        assert!(matches!(after, Err(Error::Ended)), "{why:?}: {after:?}");
        assert!(inner.state().waiting.is_empty(), "{why:?}");
        assert!(heard.try_recv().is_err(), "{why:?}: told once");
    }
}

/// Ended by our hand, the end is no news, and what waits hears of it all
/// the same.
#[test]
fn a_cast_we_end_tells_nothing_of_it() {
    let (fake, inner, gate, mut heard) = held(read);
    assert!(inner.state().end(), "on till then");
    let (answer, told) = asked_before(&inner, &mut heard, || {
        fake.go_away();
        gate.send(()).unwrap();
    });
    assert!(matches!(answer, Err(Error::Ended)), "{answer:?}");
    assert_eq!(told, None);
}
