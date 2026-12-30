use std::net::{Ipv4Addr, TcpListener};
use std::thread;

use network::events::wait;
use serde_json::json;

use super::*;
use crate::fake::{FakeServer, Manners, OUTPUT, State as Fake, TOKEN, ZONE, zone};
use crate::tests::{client_of, enabled, extension, let_in, on};
use crate::{Ended, Event};

const SECOND: Duration = Duration::from_secs(1);

fn standing(standing: Standing) -> Option<ClientEvent> {
    Some(ClientEvent::Standing(standing))
}

/// `ask` of `client`, on a thread of its own.
fn meanwhile<T: Send + 'static>(
    client: &Client,
    ask: impl FnOnce(&Client) -> T + Send + 'static,
) -> JoinHandle<T> {
    let client = client.clone();
    thread::spawn(move || ask(&client))
}

#[test]
fn an_extension_waits_for_the_user_to_enable_it() {
    let fake = FakeServer::start();
    let (client, mut events, clock) = client_of(&fake, None);
    assert_eq!(wait(&mut events), standing(Standing::Asking));
    let waited = meanwhile(&client, |client| client.wait_until_enabled(SECOND));
    // The connection's silence is waited on too.
    clock.until_waiting(2);
    // Answered in turn, so the one that waits knows by now that it asks.
    client.wait_until_connected(SECOND).unwrap();
    clock.until_waiting(2);
    clock.step(SECOND);
    let refused = waited.join().unwrap();
    assert!(matches!(refused, Err(Error::NotEnabled)), "{refused:?}");
    assert!(events.try_recv().is_err(), "nothing changed");

    let waited = meanwhile(&client, |client| client.wait_until_enabled(SECOND));
    clock.until_waiting(2);
    fake.enable();
    waited
        .join()
        .unwrap()
        .expect("enabled while it's waited for");
    assert_eq!(wait(&mut events), Some(ClientEvent::Token(TOKEN.into())));
    let zones = enabled(&mut events);
    assert_eq!(zones.len(), 1);
    client.wait_until_enabled(SECOND).expect("it is");
    client.wait_until_connected(SECOND).expect("that too");
}

#[test]
fn a_server_is_waited_for_till_its_asked_to_let_it_in() {
    let fake = FakeServer::start();
    let (client, mut events, _) = client_of(&fake, None);
    client
        .wait_until_connected(SECOND)
        .expect("asked, its time standing still");
    assert_eq!(wait(&mut events), standing(Standing::Asking));
    client.wait_until_connected(SECOND).expect("it is");
}

#[test]
fn one_known_by_its_token_is_let_in_at_once() {
    let fake = FakeServer::start();
    let (_client, mut events, _) = client_of(&fake, Some(TOKEN));
    loop {
        match wait(&mut events) {
            Some(ClientEvent::Standing(Standing::Enabled(_))) => break,
            Some(ClientEvent::Standing(_)) => {}
            other => panic!("the token is kept already: {other:?}"),
        }
    }
    let state = fake.state();
    let said = state.asked("register")[0];
    assert_eq!(said["token"], TOKEN);
    assert_eq!(said["extension_id"], extension().id);
    assert_eq!(said["display_name"], extension().name);
    assert_eq!(said["email"], "", "nobody's");
}

/// Told as it's asked to let it in, as it's enabled with its zones, as they
/// change, and as the server is lost, and not as a zone plays on.
#[test]
fn a_client_tells_as_its_standing_or_zones_change() {
    let fake = FakeServer::start();
    let (client, mut events, _) = client_of(&fake, None);
    assert_eq!(wait(&mut events), standing(Standing::Asking));
    fake.enable();
    let zones = enabled(&mut events);
    assert_eq!(zones.len(), 1);
    assert_eq!(
        (zones[0].id.as_str(), &*zones[0].name),
        (ZONE, "Living Room")
    );

    // What it answers next, it says after the zone's place.
    fake.report_position(60);
    assert!(client.start_session("no such zone").is_err());
    assert!(events.try_recv().is_err(), "none changed");

    fake.set_zones(vec![
        zone("kitchen", "Kitchen", OUTPUT, 5.0),
        zone("den", "Den", OUTPUT, 5.0),
    ]);
    let names: Vec<String> = (enabled(&mut events).into_iter())
        .map(|zone| zone.name)
        .collect();
    assert_eq!(names, ["Den", "Kitchen"]);
    fake.drop_connection();
    assert_eq!(wait(&mut events), standing(Standing::Away));
    drop(client);
    assert_eq!(wait(&mut events), None, "nothing more");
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
    let (client, mut events) =
        Client::start_with_clock(server, extension(), None, clock.clone()).unwrap();
    // Known as it's tried, whatever the time.
    let unreachable = client.wait_until_enabled(SECOND);
    assert!(matches!(unreachable, Err(Error::Unreachable)));
    let unreachable = client.wait_until_connected(SECOND);
    assert!(matches!(unreachable, Err(Error::Unreachable)));
    let session = client.start_session(ZONE).err();
    assert!(matches!(session, Some(Error::Unreachable)), "{session:?}");
    assert!(events.try_recv().is_err(), "it's away as it was");
}

#[test]
fn a_server_lost_is_connected_to_again() {
    let fake = FakeServer::enabled();
    let (client, mut events, clock) = let_in(&fake);
    let mut session = client.start_session(ZONE).unwrap();
    fake.drop_connection();
    assert_eq!(wait(&mut session), Some(Event::Ended(Ended::Gone)));
    assert_eq!(wait(&mut session), None);
    assert_eq!(wait(&mut events), standing(Standing::Away));
    clock.until_waiting(1);
    assert!(client.start_session(ZONE).is_err());

    clock.until_waiting(1);
    clock.step(AGAIN);
    enabled(&mut events);
    assert_eq!(fake.state().asked("register")[1]["token"], TOKEN);
    client.start_session(ZONE).expect("a session again");
}

/// Who waits for the server has it connected to again with no more delay.
#[test]
fn a_server_lost_is_connected_to_at_once_for_who_waits_for_it() {
    let fake = FakeServer::enabled();
    let (client, mut events, clock) = let_in(&fake);
    fake.drop_connection();
    assert_eq!(wait(&mut events), standing(Standing::Away));
    clock.until_waiting(1);
    client.wait_until_enabled(SECOND).expect("the time stands");
    enabled(&mut events);
}

#[test]
fn a_server_that_says_nothing_for_long_is_lost() {
    let fake = FakeServer::enabled();
    let (_client, mut events, clock) = let_in(&fake);
    clock.until_waiting(1);
    clock.step(SILENCE - SECOND);
    fake.ask("com.roonlabs.ping:1/ping");
    assert!(fake.wait_for(|state| !state.asked("Success").is_empty()));
    clock.until_waiting(1);
    clock.step(SILENCE - SECOND);
    clock.until_waiting(1);
    assert!(events.try_recv().is_err(), "it was heard since");
    clock.step(SECOND);
    assert_eq!(wait(&mut events), standing(Standing::Away));
    assert!(fake.wait_for(|state| state.ended == 1));
}

#[test]
fn what_the_server_asks_is_answered() {
    let fake = FakeServer::enabled();
    let (_client, _events, _) = let_in(&fake);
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
    let (_client, mut events, clock) = client_of(&fake, None);
    assert!(fake.wait_for(|state| state.ended == 1));
    clock.until_waiting(1);
    // It told that it asked, if that's heard before it's of no more use.
    let last = wait_for_last(&mut events);
    assert_eq!(last, standing(Standing::Away));
    fake.state().manners = Manners::Answers;
    clock.step(AGAIN);
    enabled(&mut events);
}

/// The last of the events that are there.
fn wait_for_last(events: &mut Receiver<ClientEvent>) -> Option<ClientEvent> {
    let mut last = wait(events);
    while let Ok(event) = events.try_recv() {
        last = Some(event);
    }
    last
}

#[test]
fn a_request_refused_or_not_answered_is_an_error() {
    let fake = FakeServer::enabled();
    let (client, _events, clock) = let_in(&fake);
    let refused = client.start_session("no such zone").err();
    assert!(
        matches!(&refused, Some(Error::Refused { said, .. }) if said == "ZoneNotFound"),
        "{refused:?}"
    );
    fake.state().manners = Manners::Silent;
    let asked = meanwhile(&client, |client| client.start_session(ZONE).map(drop));
    assert!(fake.wait_for(|state| state.asked("begin_session").len() == 2));
    clock.until_waiting(2);
    clock.step(ANSWER);
    let late = asked.join().unwrap();
    assert!(matches!(late, Err(Error::Timeout(_))), "{late:?}");

    // One begun after all is ended, as nobody has it.
    fake.answer_at_last();
    assert!(fake.wait_for(|state| state.asked("end_session").len() == 1));
}

/// An answer goes to who asked, however late it is and whatever was asked
/// since.
#[test]
fn an_answer_too_late_isnt_taken_for_the_next_ones() {
    let fake = FakeServer::enabled();
    let (client, _events, clock) = let_in(&fake);
    let mute = |client: &Client| client.request("mute", json!({}), "Success");
    fake.state().manners = Manners::Silent;
    let asked = meanwhile(&client, mute);
    assert!(fake.wait_for(|state| state.asked("mute").len() == 1));
    clock.until_waiting(2);
    clock.step(ANSWER);
    let late = asked.join().unwrap();
    assert!(matches!(late, Err(Error::Timeout(_))), "{late:?}");

    fake.answer_at_last();
    fake.state().manners = Manners::Refuses;
    let refused = mute(&client);
    assert!(matches!(refused, Err(Error::Refused { .. })), "{refused:?}");
}

#[test]
fn a_request_the_server_goes_away_in_the_middle_of_ends() {
    let mut fake = FakeServer::enabled();
    let mut session = on(&fake);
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
    let (client, mut events, _) = let_in(&fake);
    let another = client.clone();
    drop(client);
    another.wait_until_enabled(SECOND).expect("still there");
    assert!(events.try_recv().is_err());
    drop(another);
    assert!(fake.wait_for(|state| state.ended == 1));
}

/// A session needs its client no more, and has its server told that it's
/// over before that's left.
#[test]
fn a_session_goes_on_with_its_client_let_go_of() {
    let fake = FakeServer::enabled();
    let (client, _events, _) = let_in(&fake);
    let mut session = client.start_session(ZONE).unwrap();
    drop(client);
    session.set_muted(OUTPUT, true).unwrap();
    assert_eq!(fake.state().ended, 0);
    drop(session);
    assert!(fake.wait_for(|state| state.ended == 1));
    assert_eq!(fake.state().asked("end_session").len(), 1);
}
