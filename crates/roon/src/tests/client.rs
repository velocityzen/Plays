use std::net::{Ipv4Addr, TcpListener};
use std::sync::mpsc;
use std::thread;

use serde_json::json;

use super::*;
use crate::fake::{FakeServer, Manners, OUTPUT, State as Fake, TOKEN, ZONE, zone};
use crate::tests::{client_of, extension, let_in, on};
use crate::{Ended, Event};

const SECOND: Duration = Duration::from_secs(1);

/// Once `fake` was asked for the zones, `times` or more, it said them.
fn subscribed(fake: &FakeServer, times: usize) -> bool {
    fake.wait_for(|state| state.asked("subscribe_zones").len() >= times)
}

/// Waits `within` for `client` to be enabled, stepped there.
fn enabled(client: &Client, clock: &Clock, waiting: usize) -> Result<()> {
    let waits = client.clone();
    let waited = thread::spawn(move || waits.wait_until_enabled(SECOND));
    clock.until_waiting(waiting);
    clock.step(SECOND);
    waited.join().unwrap()
}

#[test]
fn an_extension_waits_for_the_user_to_enable_it() {
    let fake = FakeServer::start();
    let (client, clock, tokens) = client_of(&fake, None);
    assert!(fake.wait_for(|state| !state.asked("register").is_empty()));
    // The connection's silence is waited on too.
    let refused = enabled(&client, &clock, 2);
    assert!(matches!(refused, Err(Error::NotEnabled)), "{refused:?}");
    assert_eq!(client.standing(), Standing::Asking);
    assert_eq!(client.zones(), []);
    assert!(tokens.lock().unwrap().is_empty());

    let waits = client.clone();
    let waited = thread::spawn(move || waits.wait_until_enabled(SECOND));
    clock.until_waiting(2);
    fake.enable();
    waited
        .join()
        .unwrap()
        .expect("enabled while it's waited for");
    assert_eq!(client.standing(), Standing::Enabled);
    assert_eq!(*tokens.lock().unwrap(), [TOKEN]);
    client.wait_until_enabled(Duration::ZERO).expect("at once");
    // Its answer may be read before it's noted that it was asked.
    client.0.inner.now_asking();
    assert_eq!(client.standing(), Standing::Enabled);
}

#[test]
fn a_server_is_waited_for_till_its_asked_to_let_it_in() {
    let fake = FakeServer::start();
    let (client, _, _) = client_of(&fake, None);
    client
        .wait_until_connected(SECOND)
        .expect("asked, its time standing still");
    assert_eq!(client.standing(), Standing::Asking);
    client
        .wait_until_connected(Duration::ZERO)
        .expect("at once");
}

#[test]
fn one_known_by_its_token_is_let_in_at_once() {
    let fake = FakeServer::start();
    let (client, _, tokens) = client_of(&fake, Some(TOKEN));
    assert!(subscribed(&fake, 1));
    assert_eq!(client.standing(), Standing::Enabled);
    assert!(tokens.lock().unwrap().is_empty(), "it's kept already");
    let state = fake.state();
    let said = state.asked("register")[0];
    assert_eq!(said["token"], TOKEN);
    assert_eq!(said["extension_id"], extension().id);
    assert_eq!(said["display_name"], extension().name);
    assert_eq!(said["email"], "", "nobody's");
}

#[test]
fn the_zones_are_told_as_they_change() {
    let fake = FakeServer::enabled();
    let (client, _) = let_in(&fake);
    let zones = client.zones();
    assert_eq!(zones.len(), 1);
    assert_eq!(
        (zones[0].id.as_str(), &*zones[0].name),
        (ZONE, "Living Room")
    );
    assert_eq!(client.zone(ZONE), Some(zones[0].clone()));

    fake.set_zones(vec![zone("den", "Den", OUTPUT, 5.0)]);
    // What it answers next, it says after them.
    assert!(client.start_session("no such zone").is_err());
    let names: Vec<String> = client.zones().into_iter().map(|zone| zone.name).collect();
    assert_eq!(names, ["Den"]);
    assert_eq!(client.zone(ZONE), None);
}

/// Told as it's asked to let it in, as it's enabled, as its zones come and
/// change, and as the server is lost, and not as a zone plays on.
#[test]
fn what_shows_a_client_is_told_as_its_standing_or_zones_change() {
    let fake = FakeServer::start();
    let clock = Clock::stepped(Instant::now());
    let (changed, changes) = mpsc::channel();
    let client = Client::start_with_clock(
        fake.server(),
        extension(),
        None,
        |_| {},
        move || changed.send(()).unwrap(),
        clock.clone(),
    )
    .unwrap();
    let next = || changes.recv().unwrap();
    next();
    assert_eq!(client.standing(), Standing::Asking);
    fake.enable();
    next();
    assert_eq!(client.standing(), Standing::Enabled);
    next();
    assert!(client.zone(ZONE).is_some());

    // What it answers next, it says after the zone's place.
    fake.report_position(60);
    assert!(client.start_session("no such zone").is_err());
    assert!(changes.try_recv().is_err(), "none changed");

    fake.set_zones(vec![zone("den", "Den", OUTPUT, 5.0)]);
    next();
    assert_eq!(client.zones().len(), 1);
    fake.drop_connection();
    next();
    assert_eq!(client.standing(), Standing::Away);
    drop(client);
    assert!(changes.recv().is_err(), "nothing more");
}

#[test]
fn a_server_that_isnt_there_cant_be_reached() {
    // A port nothing listens on any more.
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    let server = Server {
        address,
        ..FakeServer::start().server()
    };
    let clock = Clock::stepped(Instant::now());
    let client =
        Client::start_with_clock(server, extension(), None, |_| {}, || {}, clock.clone()).unwrap();
    clock.until_waiting(1);
    assert_eq!(client.standing(), Standing::Away);
    let unreachable = enabled(&client, &clock, 2);
    assert!(matches!(unreachable, Err(Error::Unreachable)));
    let waits = client.clone();
    let waited = thread::spawn(move || waits.wait_until_connected(SECOND));
    clock.until_waiting(2);
    clock.step(SECOND);
    let unreachable = waited.join().unwrap();
    assert!(matches!(unreachable, Err(Error::Unreachable)));
    assert!(matches!(
        client.start_session(ZONE),
        Err(Error::Unreachable)
    ));
}

#[test]
fn a_server_lost_is_connected_to_again() {
    let fake = FakeServer::enabled();
    let (client, clock) = let_in(&fake);
    let (_session, mut events) = client.start_session(ZONE).unwrap();
    fake.drop_connection();
    let ended = network::events::wait(&mut events);
    assert_eq!(ended, Some(Event::Ended(Ended::Gone)));
    clock.until_waiting(1);
    assert_eq!(client.standing(), Standing::Away);
    assert_eq!(client.zones(), []);
    assert!(client.start_session(ZONE).is_err());

    clock.step(AGAIN);
    assert!(subscribed(&fake, 2));
    assert_eq!(client.standing(), Standing::Enabled);
    assert_eq!(fake.state().asked("register")[1]["token"], TOKEN);
    client.start_session(ZONE).expect("a session again");
}

#[test]
fn a_server_that_says_nothing_for_long_is_lost() {
    let fake = FakeServer::enabled();
    let (client, clock) = let_in(&fake);
    clock.until_waiting(1);
    clock.step(SILENCE - SECOND);
    fake.ask("com.roonlabs.ping:1/ping");
    assert!(fake.wait_for(|state| !state.asked("Success").is_empty()));
    clock.until_waiting(1);
    clock.step(SILENCE - SECOND);
    clock.until_waiting(1);
    assert_eq!(client.standing(), Standing::Enabled, "it was heard since");
    clock.step(SECOND);
    assert!(fake.wait_for(|state| state.ended == 1));
}

#[test]
fn what_the_server_asks_is_answered() {
    let fake = FakeServer::enabled();
    let (_client, _clock) = let_in(&fake);
    fake.ping();
    fake.ask("com.example.other:1/do");
    let answered = |state: &Fake| {
        let answers = state.asked("InvalidRequest");
        answers.len() == 1 && answers[0]["error"] == "unknown service"
    };
    assert!(fake.wait_for(answered));
}

#[test]
fn one_turned_away_asks_again_later() {
    let fake = FakeServer::enabled();
    fake.state().manners = Manners::Refuses;
    let (client, clock, tokens) = client_of(&fake, None);
    assert!(fake.wait_for(|state| state.ended == 1));
    clock.until_waiting(1);
    assert_eq!(client.standing(), Standing::Away);
    assert!(tokens.lock().unwrap().is_empty());
    fake.state().manners = Manners::Answers;
    clock.step(AGAIN);
    assert!(subscribed(&fake, 1));
}

#[test]
fn a_request_refused_or_not_answered_is_an_error() {
    let fake = FakeServer::enabled();
    let (client, clock) = let_in(&fake);
    let refused = client.start_session("no such zone").err();
    assert!(
        matches!(&refused, Some(Error::Refused { said, .. }) if said == "ZoneNotFound"),
        "{refused:?}"
    );
    fake.state().manners = Manners::Silent;
    let waits = client.clone();
    let asked = thread::spawn(move || waits.start_session(ZONE).map(drop));
    clock.until_waiting(2);
    clock.step(ANSWER);
    let late = asked.join().unwrap();
    assert!(matches!(late, Err(Error::Timeout(_))), "{late:?}");

    // One begun after all is ended, as nobody has it.
    fake.answer_at_last();
    assert!(fake.wait_for(|state| state.asked("end_session").len() == 1));
}

#[test]
fn an_answer_too_late_isnt_waited_for_any_more() {
    let fake = FakeServer::enabled();
    let (client, clock) = let_in(&fake);
    fake.state().manners = Manners::Silent;
    let waits = client.clone();
    let asked = thread::spawn(move || {
        let inner = &waits.0.inner;
        inner.request("mute", json!({}), "Success")
    });
    clock.until_waiting(2);
    let before = client.0.inner.state().asked.len();
    clock.step(ANSWER);
    let late = asked.join().unwrap();
    assert!(matches!(late, Err(Error::Timeout(_))), "{late:?}");
    assert_eq!(client.0.inner.state().asked.len(), before - 1);
}

#[test]
fn a_request_the_server_goes_away_in_the_middle_of_ends() {
    let mut fake = FakeServer::enabled();
    let (session, _events) = on(&fake);
    fake.state().manners = Manners::Silent;
    let asked = thread::spawn(move || session.set_muted(OUTPUT, true));
    assert!(fake.wait_for(|state| state.asked("mute").len() == 1));
    fake.go_away();
    let gone = asked.join().unwrap();
    assert!(matches!(gone, Err(Error::Unreachable)), "{gone:?}");
}

#[test]
fn a_client_let_go_of_leaves_the_server() {
    let fake = FakeServer::enabled();
    let (client, _) = let_in(&fake);
    let another = client.clone();
    drop(client);
    assert_eq!(another.standing(), Standing::Enabled);
    drop(another);
    assert!(fake.wait_for(|state| state.ended == 1));
}
