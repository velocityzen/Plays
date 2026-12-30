use std::sync::mpsc;

use network::events::{MAX_WAITING, wait};

use super::*;

/// A device, and the last part of its address.
#[derive(Clone, PartialEq, Debug)]
struct Tv {
    id: String,
    at: u8,
}

impl Identified for Tv {
    fn id(&self) -> &str {
        &self.id
    }
}

fn tv(id: usize, at: u8) -> Tv {
    Tv {
        id: format!("{id:03}"),
        at,
    }
}

#[test]
fn each_device_found_is_listed_and_told_of_till_the_search_ends() {
    let (search, news) = events();
    let listed = Listed::default();
    let (told, heard) = mpsc::channel();
    listed
        .follow("devices listed", news, move || told.send(()).unwrap())
        .unwrap();
    let many = MAX_WAITING * 2;
    for n in 0..many {
        assert!(search.tell(Found::Added(tv(n, 1))));
    }
    (0..many).for_each(|_| heard.recv().unwrap());
    assert_eq!(listed.all().len(), many);

    search.tell(Found::Changed(tv(7, 2)));
    heard.recv().unwrap();
    assert_eq!(listed.get("007"), Some(tv(7, 2)), "where it is now");
    search.tell(Found::Removed(tv(7, 2)));
    heard.recv().unwrap();
    assert_eq!(listed.get("007"), None);

    drop(search);
    assert!(heard.recv().is_err(), "its thread ends");
    assert_eq!(listed.all().len(), many - 1, "the last it knew of");
}

#[test]
fn a_bell_rung_many_times_is_heard_once_till_it_rings_again() {
    let (bell, mut rung) = Bell::new();
    assert!(rung.try_recv().is_err(), "not rung yet");
    for _ in 0..MAX_WAITING * 2 {
        bell.clone().ring();
    }
    assert!(wait(&mut rung).is_some());
    assert!(rung.try_recv().is_err(), "once");
    bell.ring();
    assert!(wait(&mut rung).is_some(), "again");
    drop(rung);
    bell.ring();
}
