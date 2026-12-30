use std::net::SocketAddr;

use super::*;
use crate::events::{MAX_WAITING, Receiver, events};

/// A device, where it is.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Tv {
    pub(super) id: String,
    pub(super) at: SocketAddr,
}

impl Identified for Tv {
    fn id(&self) -> &str {
        &self.id
    }
}

pub(super) fn tv(id: &str, last: u8) -> Tv {
    Tv {
        id: id.into(),
        at: SocketAddr::from(([192, 168, 1, last], 7000)),
    }
}

/// The news that waits, read.
fn read(receiver: &mut Receiver<Found<Tv>>) -> Vec<Found<Tv>> {
    std::iter::from_fn(|| receiver.try_recv().ok()).collect()
}

/// `news` read by one that lists the devices.
fn listed(list: &mut Devices<Tv>, receiver: &mut Receiver<Found<Tv>>) -> Vec<Tv> {
    for found in read(receiver) {
        list.take(found);
    }
    list.iter().cloned().collect()
}

#[test]
fn each_device_found_is_listed_however_many_wait() {
    let (events, mut receiver) = events();
    let many = MAX_WAITING * 3;
    for n in 0..many {
        assert!(events.tell(Found::Added(tv(&format!("{n:03}"), n as u8))));
    }
    let mut list = Devices::default();
    let all: Vec<Tv> = (0..many).map(|n| tv(&format!("{n:03}"), n as u8)).collect();
    assert_eq!(listed(&mut list, &mut receiver), all);

    // Gone again, all at once, they're gone from the list.
    for device in &all {
        assert!(events.tell(Found::Removed(device.clone())));
    }
    assert_eq!(listed(&mut list, &mut receiver), []);
}

#[test]
fn a_device_that_appears_and_leaves_unread_is_no_news() {
    let (events, mut receiver) = events();
    events.tell(Found::Added(tv("den", 20)));
    events.tell(Found::Added(tv("attic", 30)));
    events.tell(Found::Changed(tv("den", 21)));
    events.tell(Found::Removed(tv("den", 21)));
    assert_eq!(read(&mut receiver), [Found::Added(tv("attic", 30))]);

    // One that was read of is said to be gone.
    events.tell(Found::Removed(tv("attic", 30)));
    assert_eq!(read(&mut receiver), [Found::Removed(tv("attic", 30))]);
}

#[test]
fn a_device_that_moves_is_listed_where_it_is_last() {
    let (events, mut receiver) = events();
    let mut list = Devices::default();
    events.tell(Found::Added(tv("den", 20)));
    // Once before it was read of: it's new still, and there.
    events.tell(Found::Changed(tv("den", 21)));
    assert_eq!(read(&mut receiver), [Found::Added(tv("den", 21))]);
    list.take(Found::Added(tv("den", 21)));

    // Then again and again, unread: one change waits.
    for last in 22..250 {
        events.tell(Found::Changed(tv("den", last)));
    }
    let news = read(&mut receiver);
    assert_eq!(news, [Found::Changed(tv("den", 249))]);
    news.into_iter().for_each(|found| list.take(found));
    assert_eq!(list.get("den"), Some(&tv("den", 249)));

    // Gone, and back elsewhere, unread: it moved.
    events.tell(Found::Removed(tv("den", 249)));
    events.tell(Found::Added(tv("den", 20)));
    assert_eq!(read(&mut receiver), [Found::Changed(tv("den", 20))]);
}

#[test]
fn one_never_heard_of_is_not_there_to_remove() {
    let mut list = Devices::default();
    list.take(Found::Removed(tv("den", 20)));
    assert_eq!(list.iter().count(), 0);
    assert_eq!(list.get("den"), None);
    list.take(Found::Changed(tv("den", 20)));
    assert_eq!(
        list.get("den"),
        Some(&tv("den", 20)),
        "news of it is enough"
    );
}
