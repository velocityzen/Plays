//! A session's own ways with a device: launching the app as it starts,
//! statuses it can't read, and what was loaded before ours.

use std::time::Duration;

use serde_json::{Value, json};

use super::MOST_BEFORE;
use crate::fake::{FakeDevice, Kind};
use crate::proto::{MEDIA, RECEIVER};
use crate::tests::{casting, ended, film, wait_for_event};
use crate::*;

#[test]
fn a_device_slow_to_start_the_app_is_asked_till_it_has() {
    let fake = FakeDevice::start(Kind::Tv);
    fake.state().starting = 3;
    let (session, _events) = Session::connect(&fake.device()).expect("cast to once it's up");
    assert_eq!(
        fake.state().received(RECEIVER, "GET_STATUS").len(),
        3,
        "asked again while it started, and no more"
    );
    session.load(&film(), &Load::default()).expect("it plays");
}

#[test]
fn a_device_that_never_starts_the_app_isnt_cast_to() {
    let fake = FakeDevice::start(Kind::Tv);
    fake.state().starting = u32::MAX;
    let Err(error) = Session::connect(&fake.device()) else {
        panic!("cast to an app never up");
    };
    assert!(
        matches!(&error, Error::Timeout(what) if what == "LAUNCH"),
        "{error}"
    );
}

fn statuses(statuses: Vec<Value>) -> Value {
    json!({"type": "MEDIA_STATUS", "requestId": 0, "status": statuses})
}

#[test]
fn a_status_it_cant_read_is_passed_over_for_the_rest() {
    let (fake, _session, mut events) = casting();
    let ours = fake.state().playing.as_ref().unwrap().media_session;
    let paused = json!({"mediaSessionId": ours, "playerState": "PAUSED", "currentTime": 7});
    fake.say(
        MEDIA,
        &statuses(vec![json!({"playerState": "PLAYING"}), paused]),
    );
    let told = wait_for_event(
        &mut events,
        Duration::from_secs(5),
        |event| matches!(event, Event::Media(status) if status.state == PlayerState::Paused),
    );
    let Some(Event::Media(status)) = told else {
        panic!("the one it reads is told");
    };
    assert_eq!(status.position, 7.0);
    assert_eq!(ended(&mut events, Duration::from_millis(200)), None);
}

#[test]
fn what_was_loaded_long_before_ours_is_another_senders() {
    let (fake, session, mut events) = casting();
    let first = fake.state().playing.as_ref().unwrap().media_session;
    // Loaded again once more than it keeps of what it loaded before.
    for _ in 0..=MOST_BEFORE {
        session.load(&film(), &Load::default()).unwrap();
    }
    let playing = |media_session: u64| {
        statuses(vec![
            json!({"mediaSessionId": media_session, "playerState": "PLAYING"}),
        ])
    };
    fake.say(MEDIA, &playing(first + 1));
    assert_eq!(
        ended(&mut events, Duration::from_millis(300)),
        None,
        "one it knows it loaded is passed over"
    );
    fake.say(MEDIA, &playing(first));
    assert_eq!(
        ended(&mut events, Duration::from_secs(5)),
        Some(Ended::Replaced),
        "the first, forgotten, is another sender's"
    );
}
