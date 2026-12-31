//! A session's own ways with a device: launching the app as it starts,
//! statuses it can't read, and what was loaded before ours.

use std::thread::{self, JoinHandle};
use std::time::Instant;

use network::clock::Clock;
use network::events::{self, MAX_WAITING, wait_for};
use serde_json::{Value, json};

use super::{ASK_AGAIN, HEARTBEAT_EVERY, LAUNCH, MAX_BEFORE};
use crate::fake::{FakeDevice, Kind, State};
use crate::proto::{HEARTBEAT, MEDIA, RECEIVER};
use crate::tests::{casting, casting_by, ended, film};
use crate::*;

/// Connecting to `fake` on a thread of its own, timed by `clock`, once
/// the fake has been asked to launch the app.
fn connecting(fake: &FakeDevice, clock: &Clock) -> JoinHandle<Result<Session>> {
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
    let mut session = connecting.join().unwrap().expect("cast to once it's up");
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
    let (fake, mut session) = casting();
    let ours = fake.state().playing.as_ref().unwrap().media_session;
    let paused = json!({"mediaSessionId": ours, "playerState": "PAUSED", "currentTime": 7});
    fake.say(
        MEDIA,
        &statuses(vec![json!({"playerState": "PLAYING"}), paused]),
    );
    let told = wait_for(
        &mut session,
        |event| matches!(event, Event::Media(status) if status.state == PlayerState::Paused),
    );
    let Some(Event::Media(status)) = told else {
        panic!("the one it reads is told");
    };
    assert_eq!(status.position, 7.0);
    assert!(session.status().is_ok(), "nor did the other end it");
}

#[test]
fn what_was_loaded_long_before_ours_is_another_senders() {
    let (fake, mut session) = casting();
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
        ended(&mut session),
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
    let session = Session::connect(&fake.device(), None).unwrap();
    let identity = session.identity();
    drop(session);
    let again = Session::connect(&fake.device(), Some(identity)).unwrap();
    assert_eq!(again.identity(), identity);

    let posing = FakeDevice::start(Kind::Tv);
    assert_eq!(posing.device().id, fake.device().id);
    refused(&posing, identity);
    let its_own = Session::connect(&posing.device(), None).unwrap();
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
    let session = Session::connect(&fake.device(), None).unwrap();
    let identity = session.identity();
    drop((session, fake));

    let renewed = FakeDevice::proven(Kind::Tv);
    let again = Session::connect(&renewed.device(), Some(identity)).unwrap();
    assert_eq!(again.identity(), identity);
    drop(again);

    refused(&FakeDevice::start(Kind::Tv), identity);
    refused(&FakeDevice::proven(Kind::Tv), Fingerprint([7; 32]));
}

/// The session, asked how what it plays is on a thread of its own by a
/// device that answers nothing; and once the device was asked, what `then`
/// has it say or do. What the request comes to.
fn asked_before(
    fake: &mut FakeDevice,
    session: &mut Session,
    then: impl FnOnce(&mut FakeDevice, u64),
) -> Result<Option<MediaStatus>> {
    fake.state().silent = true;
    let before = fake.state().received(MEDIA, "GET_STATUS").len();
    thread::scope(|scope| {
        let asking = scope.spawn(|| session.status());
        let asked = |state: &State| state.received(MEDIA, "GET_STATUS").len() > before;
        assert!(fake.wait_for(asked));
        let id = (fake.state().received(MEDIA, "GET_STATUS")[before]).payload["requestId"].as_u64();
        then(fake, id.expect("the request's id"));
        asking.join().unwrap()
    })
}

/// What a fake device does to end a cast.
type End = fn(&mut FakeDevice);

/// What waits for an answer is told that the cast is over, however it ended,
/// and why is told next. Asked after, it says so at once, and nothing more
/// is told.
#[test]
fn a_request_under_way_as_the_cast_ends_says_so_and_why_is_told_next() {
    let ends: [(End, Ended); 3] = [
        (FakeDevice::go_away, Ended::Gone),
        (|fake| fake.close_app(), Ended::Stopped),
        (|fake| fake.replace(), Ended::Replaced),
    ];
    for (end, why) in ends {
        let (mut fake, mut session) = casting();
        while session.hear().is_some() {}
        let answer = asked_before(&mut fake, &mut session, |fake, _| end(fake));
        assert!(matches!(answer, Err(Error::Ended)), "{why:?}: {answer:?}");
        assert_eq!(ended(&mut session), Some(why));
        let after = session.status();
        assert!(matches!(after, Err(Error::Ended)), "{why:?}: {after:?}");
        assert_eq!(session.hear(), None, "{why:?}: told once");
        assert_eq!(events::wait(&mut session), None, "{why:?}: nor waited for");
    }
}

/// An answer to an earlier request, given up on since, isn't taken for this
/// one's, and a refusal goes to the request it refuses.
#[test]
fn a_late_answer_isnt_taken_for_the_next_requests() {
    let (mut fake, mut session) = casting();
    let ours = fake.state().playing.as_ref().unwrap().media_session;
    let at = |id: u64, position: u32| {
        json!({"type": "MEDIA_STATUS", "requestId": id, "status": [
            {"mediaSessionId": ours, "playerState": "PLAYING", "currentTime": position},
        ]})
    };
    let refusal = |id: u64| json!({"type": "INVALID_REQUEST", "requestId": id, "reason": "NO"});
    let answer = asked_before(&mut fake, &mut session, |fake, id| {
        fake.say(MEDIA, &at(id - 1, 7));
        fake.say(MEDIA, &refusal(id - 1));
        fake.say(MEDIA, &at(id, 8));
    });
    assert_eq!(answer.unwrap().map(|status| status.position), Some(8.0));
    // The late one is news all the same.
    let late = wait_for(
        &mut session,
        |event| matches!(event, Event::Media(status) if status.position == 7.0),
    );
    assert!(late.is_some());
    let refused = asked_before(&mut fake, &mut session, |fake, id| {
        fake.say(MEDIA, &refusal(id));
    });
    assert!(
        matches!(&refused, Err(Error::Refused { reason, .. }) if reason == "NO"),
        "{refused:?}"
    );
}

/// The device's word is heard once its owner asks, however long that takes:
/// the heartbeat goes on meanwhile, a device that says more than waits is
/// not taken to be silent, and all it said is there after, in order.
#[test]
fn a_session_not_heard_for_long_keeps_its_heartbeat_and_loses_nothing() {
    let clock = Clock::stepped(Instant::now());
    let (fake, mut session) = casting_by(clock.clone());
    let app = fake.state().app.clone().unwrap().session;
    let said = 3 * MAX_WAITING;
    for thousandths in 1..=said {
        let level = f64::from(u32::try_from(thousandths).unwrap()) / 1000.0;
        fake.say(
            RECEIVER,
            &json!({"type": "RECEIVER_STATUS", "requestId": 0, "status": {
                "applications": [{"sessionId": app}],
                "volume": {"level": level, "muted": false},
            }}),
        );
    }
    let before = fake.state().received(HEARTBEAT, "PING").len();
    for beat in 1..=10 {
        clock.until_waiting(1);
        clock.step(HEARTBEAT_EVERY);
        let pings = |state: &State| state.received(HEARTBEAT, "PING").len();
        assert!(fake.wait_for(|state| pings(state) >= before + beat || state.ended > 0));
        assert_eq!(pings(&fake.state()), before + beat, "pinged each time");
    }
    let mut volumes = 0;
    while volumes < said {
        match events::wait(&mut session) {
            Some(Event::Volume(_)) => volumes += 1,
            Some(Event::Media(_)) => {}
            over => panic!("{over:?} after {volumes} volumes"),
        }
    }
    assert!(session.status().is_ok(), "still on");
}

/// Ended by our hand, the end is no news.
#[test]
fn a_cast_we_end_tells_nothing_of_it() {
    let (fake, mut session) = casting();
    while session.hear().is_some() {}
    session.close_app();
    assert!(fake.state().app.is_none(), "closed");
    let after = session.status();
    assert!(matches!(after, Err(Error::Ended)), "{after:?}");
    assert_eq!(events::wait(&mut session), None);
}

/// Stopped once the cast is over already, the app there is another's: it
/// isn't told to stop.
#[test]
fn stopping_a_cast_that_is_over_tells_the_device_nothing() {
    let (fake, mut session) = casting();
    fake.launch_another_app();
    assert_eq!(ended(&mut session), Some(Ended::Stopped));
    session.stop();
    assert!(fake.state().received(RECEIVER, "STOP").is_empty());
}
