use network::events::wait;
use network::room::{MAX_KEPT, MAX_PER_ADDRESS};

use super::*;
use crate::fake::FakeServer;

impl Directory {
    /// The servers it knows of, sorted by name.
    fn servers(&self) -> Vec<Server> {
        let mut servers: Vec<Server> = self.0.values().map(|entry| entry.server.clone()).collect();
        servers.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
        servers
    }
}

fn server_at(id: &str, address: [u8; 4]) -> Server {
    Server {
        id: id.into(),
        name: "Den".into(),
        version: "2.0".into(),
        address: SocketAddr::from((address, 9330)),
    }
}

#[test]
fn a_server_is_found_and_gone_once_it_stops_answering() {
    let fake = FakeServer::start();
    let clock = Clock::stepped(Instant::now());
    let (_browser, mut found) = Browser::start_at(fake.queried_at(), clock.clone()).unwrap();
    assert_eq!(wait(&mut found), Some(Found::Added(fake.server())));
    let server = fake.server();
    drop(fake);
    clock.until_waiting(1);
    clock.step(ASK_AGAIN);
    let gone = loop {
        clock.until_waiting(1);
        if let Ok(news) = found.try_recv() {
            break news;
        }
        clock.step(ASK_EVERY);
    };
    assert_eq!(gone, Found::Removed(server));
}

#[test]
fn one_let_go_of_stops_at_once() {
    let fake = FakeServer::start();
    let clock = Clock::stepped(Instant::now());
    let (browser, mut found) = Browser::start_at(fake.queried_at(), clock).unwrap();
    assert!(wait(&mut found).is_some());
    drop(browser);
    assert_eq!(wait(&mut found), None);
}

#[test]
fn a_server_lasts_while_it_answers() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let den = server_at("den", [192, 0, 2, 7]);
    assert_eq!(
        directory.heard(den.clone(), now),
        [Found::Added(den.clone())]
    );
    let later = now + ASK_EVERY;
    assert_eq!(directory.heard(den.clone(), later), []);
    assert_eq!(directory.expire(now + GONE_AFTER), []);
    assert_eq!(directory.expire(later + GONE_AFTER), [Found::Removed(den)]);
}

#[test]
fn a_server_that_changes_is_told_so() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let den = server_at("den", [192, 0, 2, 7]);
    directory.heard(den.clone(), now);
    let renamed = Server {
        name: "Attic".into(),
        ..den
    };
    assert_eq!(
        directory.heard(renamed.clone(), now),
        [Found::Changed(renamed.clone())]
    );
    assert_eq!(directory.servers(), [renamed]);
}

#[test]
fn servers_are_listed_by_name() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let den = server_at("a", [192, 0, 2, 7]);
    let attic = Server {
        name: "Attic".into(),
        ..server_at("b", [192, 0, 2, 8])
    };
    let den_too = server_at("c", [192, 0, 2, 9]);
    for server in [&den_too, &den, &attic] {
        directory.heard(server.clone(), now);
    }
    assert_eq!(directory.servers(), [attic, den, den_too]);
}

/// One that answers is there however long it's been.
#[test]
fn servers_are_asked_again_and_again() {
    let fake = FakeServer::start();
    let clock = Clock::stepped(Instant::now());
    let (browser, mut found) = Browser::start_at(fake.queried_at(), clock.clone()).unwrap();
    assert!(wait(&mut found).is_some());
    for times in 2..5 {
        clock.until_waiting(1);
        clock.step(ASK_EVERY.max(ASK_AGAIN));
        assert!(fake.wait_for(|state| state.queries >= times));
    }
    drop(browser);
}

/// On two networks it answers at two addresses; and what claims to be it
/// answers at another.
#[test]
fn a_server_stays_where_it_was_first_heard_while_it_answers_there() {
    let mut directory = Directory::default();
    let now = Instant::now();
    let den = server_at("den", [192, 0, 2, 7]);
    let elsewhere = server_at("den", [198, 51, 100, 7]);
    directory.heard(den.clone(), now);
    assert_eq!(directory.heard(elsewhere.clone(), now), []);
    assert_eq!(directory.servers(), std::slice::from_ref(&den));
    assert_eq!(directory.expire(now + GONE_AFTER), [Found::Removed(den)]);
    let moved = directory.heard(elsewhere.clone(), now + GONE_AFTER);
    assert_eq!(moved, [Found::Added(elsewhere)]);
}

#[test]
fn no_more_are_kept_than_there_is_room_for() {
    let mut directory = Directory::default();
    let now = Instant::now();
    for n in 0..=MAX_PER_ADDRESS {
        let found = directory.heard(server_at(&n.to_string(), [192, 0, 2, 7]), now);
        assert_eq!(found.is_empty(), n == MAX_PER_ADDRESS, "{n}");
    }
    for n in 0..MAX_KEPT * 2 {
        let [_, _, high, low] = u32::try_from(n).unwrap().to_be_bytes();
        directory.heard(server_at(&format!("server {n}"), [10, 0, high, low]), now);
    }
    assert_eq!(directory.servers().len(), MAX_KEPT);
}
