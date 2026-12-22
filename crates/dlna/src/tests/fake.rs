use std::thread::{self, JoinHandle};

use super::*;
use crate::soap;

/// Longer than any test runs: an answer is waited for till it comes.
const LONG: Duration = Duration::from_secs(3600);

/// Have `device` given `uri` to play, on a thread of its own.
fn load(device: &Device, uri: &str) -> JoinHandle<crate::Result<soap::Answer>> {
    let service = device.av_transport.clone();
    let uri = uri.to_owned();
    thread::spawn(move || {
        let args = [
            ("InstanceID", "0"),
            ("CurrentURI", uri.as_str()),
            ("CurrentURIMetaData", ""),
        ];
        soap::call(&service, "SetAVTransportURI", &args, LONG)
    })
}

/// An action's answer held waits, its call taken and done, till answers
/// are let go of; then it comes, and none waits.
#[test]
fn an_answer_held_comes_once_let_go_of() {
    let fake = FakeRenderer::start(Kind::Tv);
    let device = fake.device();
    fake.state().answers_held = true;
    let loading = load(&device, "http://192.0.2.1/held.mp4");
    assert!(fake.wait_for(|state| state.answers_waiting == 1));
    {
        let state = fake.state();
        assert_eq!(state.received("SetAVTransportURI").len(), 1, "taken");
        assert_eq!(state.uri, "http://192.0.2.1/held.mp4", "and done");
    }
    assert!(!loading.is_finished(), "held");
    fake.state().answers_held = false;
    assert!(loading.join().unwrap().is_ok());
    assert_eq!(fake.state().answers_waiting, 0);
    // Not held, an answer comes at once.
    assert!(
        load(&device, "http://192.0.2.1/next.mp4")
            .join()
            .unwrap()
            .is_ok()
    );
    assert_eq!(fake.state().answers_waiting, 0);
}

/// While an answer is held, what's asked meanwhile is taken and done, its
/// answer held too: both come once let go of.
#[test]
fn what_is_asked_while_an_answer_is_held_is_taken_and_held_too() {
    let fake = FakeRenderer::start(Kind::Tv);
    let device = fake.device();
    fake.state().answers_held = true;
    let first = load(&device, "http://192.0.2.1/first.mp4");
    assert!(fake.wait_for(|state| state.answers_waiting == 1));
    let second = load(&device, "http://192.0.2.1/second.mp4");
    assert!(fake.wait_for(|state| state.answers_waiting == 2));
    assert_eq!(fake.state().uri, "http://192.0.2.1/second.mp4", "done");
    fake.state().answers_held = false;
    assert!(first.join().unwrap().is_ok());
    assert!(second.join().unwrap().is_ok());
    assert_eq!(fake.state().answers_waiting, 0);
}

/// Answers held from an action on: what's asked before that is answered,
/// and that and what's asked after is held.
#[test]
fn answers_are_held_from_an_action_on() {
    let fake = FakeRenderer::start(Kind::Tv);
    let device = fake.device();
    fake.state().held_from = Some("SetAVTransportURI".into());
    let ask = |action: &'static str| {
        let service = device.av_transport.clone();
        thread::spawn(move || soap::call(&service, action, &[("InstanceID", "0")], LONG))
    };
    assert!(ask("GetPositionInfo").join().unwrap().is_ok());
    let loading = load(&device, "http://192.0.2.1/held.mp4");
    assert!(fake.wait_for(|state| state.answers_waiting == 1));
    let asking = ask("GetPositionInfo");
    assert!(fake.wait_for(|state| state.answers_waiting == 2));
    fake.state().answers_held = false;
    assert!(loading.join().unwrap().is_ok());
    assert!(asking.join().unwrap().is_ok());
    // Once let go of, it isn't held again.
    let loading = load(&device, "http://192.0.2.1/next.mp4");
    assert!(loading.join().unwrap().is_ok());
}

/// One held as it goes away is answered, and it goes.
#[test]
fn an_answer_held_as_it_goes_away_comes() {
    let mut fake = FakeRenderer::start(Kind::Speaker);
    let device = fake.device();
    fake.state().answers_held = true;
    let loading = load(&device, "http://192.0.2.1/held.mp4");
    assert!(fake.wait_for(|state| state.answers_waiting == 1));
    fake.go_away();
    assert!(loading.join().unwrap().is_ok(), "answered as it went");
    let state = fake.state();
    assert!(!state.answers_held);
    assert_eq!(state.answers_waiting, 0);
}
