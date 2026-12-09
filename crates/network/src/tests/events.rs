use std::thread;

use super::*;

/// What's waiting, read.
fn read<T>(receiver: &mut Receiver<T>) -> Vec<T> {
    let mut read = Vec::new();
    while let Ok(event) = receiver.try_recv() {
        read.push(event);
    }
    read
}

#[test]
fn events_are_read_as_they_were_sent_from_any_clone() {
    let (events, mut receiver) = events();
    let other = events.clone();
    assert!(events.send(1));
    assert!(other.send(2));
    assert!(events.send(3));
    assert_eq!(read(&mut receiver), [1, 2, 3]);
    assert!(other.send(4));
    assert_eq!(read(&mut receiver), [4]);
}

/// Past the most waiting, unread, those sent are let go of, however many
/// clones send them, till some are read.
#[test]
fn past_the_most_waiting_events_are_let_go_of_till_some_are_read() {
    let (events, mut receiver) = events();
    let clones: Vec<Events<usize>> = (0..4).map(|_| events.clone()).collect();
    let sent = (0..MOST_WAITING * 3)
        .filter(|&n| clones[n % clones.len()].send(n))
        .count();
    assert_eq!(sent, MOST_WAITING);
    assert!(!events.send(1000), "nor from the first");
    let waiting = read(&mut receiver);
    assert_eq!(waiting, (0..MOST_WAITING).collect::<Vec<_>>());
    assert!(events.send(1000), "room again");
    assert_eq!(read(&mut receiver), [1000]);
}

/// The last gets there however many wait, after them; then the events
/// end, and none sent after are.
#[test]
fn the_last_gets_there_however_many_wait_and_ends_them() {
    let (events, mut receiver) = events();
    let other = events.clone();
    for n in 0..MOST_WAITING * 2 {
        events.send(n);
    }
    assert!(other.last(usize::MAX));
    assert!(!events.send(1), "none after the last");
    assert!(!other.last(2), "nor another last");
    let read = read(&mut receiver);
    assert_eq!(read.len(), MOST_WAITING + 1);
    assert_eq!(read.last(), Some(&usize::MAX));
    assert_eq!(
        receiver.try_recv(),
        Err(futures_channel::mpsc::TryRecvError::Closed),
        "they end"
    );
}

/// Sent from another thread, as a device's are, they're read.
#[test]
fn events_sent_from_other_threads_are_read() {
    let (events, mut receiver) = events();
    let sending = thread::spawn(move || {
        events.send("playing");
        events.last("ended")
    });
    assert!(sending.join().unwrap());
    assert_eq!(read(&mut receiver), ["playing", "ended"]);
}

/// Nothing reading them, none are sent, the last neither.
#[test]
fn with_nothing_reading_none_are_sent() {
    let (events, receiver) = events();
    drop(receiver);
    assert!(!events.send(1));
    assert!(!events.last(2));
}
