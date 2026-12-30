use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::task::Waker;
use std::thread;
use std::time::Duration;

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
    let sent = (0..MAX_WAITING * 3)
        .filter(|&n| clones[n % clones.len()].send(n))
        .count();
    assert_eq!(sent, MAX_WAITING);
    assert!(!events.send(1000), "nor from the first");
    let waiting = read(&mut receiver);
    assert_eq!(waiting, (0..MAX_WAITING).collect::<Vec<_>>());
    assert!(events.send(1000), "room again");
    assert_eq!(read(&mut receiver), [1000]);
}

/// The last gets there however many wait, after them; then the events
/// end, and none sent after are.
#[test]
fn the_last_gets_there_however_many_wait_and_ends_them() {
    let (events, mut receiver) = events();
    let other = events.clone();
    for n in 0..MAX_WAITING * 2 {
        events.send(n);
    }
    assert!(!events.ended());
    assert!(other.last(usize::MAX));
    assert!(events.ended() && other.ended(), "for every clone");
    assert!(!events.send(1), "none after the last");
    assert!(!other.last(2), "nor another last");
    let read = read(&mut receiver);
    assert_eq!(read.len(), MAX_WAITING + 1);
    assert_eq!(read.last(), Some(&usize::MAX));
    assert_eq!(
        receiver.try_recv(),
        Err(TryRecvError::Disconnected),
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
    assert!(events.ended(), "over all the same");
}

/// Whether the events had ended as what waits for them was woken, which
/// asks them: they aren't held then.
struct Asks(Events<u32>, AtomicBool);

impl Wake for Asks {
    fn wake(self: Arc<Self>) {
        self.1.store(self.0.ended(), Ordering::Relaxed);
    }
}

/// The last is there by the time what waits for it is woken, and they've
/// ended.
#[test]
fn the_last_is_there_and_they_ended_by_the_time_a_wait_is_woken() {
    let (events, mut receiver) = events();
    let asks = Arc::new(Asks(events.clone(), AtomicBool::new(false)));
    let waker = Waker::from(Arc::clone(&asks));
    let waiting = receiver.poll(&Context::from_waker(&waker));
    assert!(waiting.is_pending());
    assert!(events.last(1));
    assert!(asks.1.load(Ordering::Relaxed), "ended");
    assert_eq!(read(&mut receiver), [1]);
}

/// What waits unread when the receiver goes may be the last to hold the
/// events: they end with it.
#[test]
fn unread_events_that_hold_the_events_go_with_the_receiver() {
    struct Holds(#[expect(dead_code)] Option<Events<Holds>>);
    let (events, receiver) = events();
    assert!(events.send(Holds(Some(events.clone()))));
    drop(receiver);
    assert!(!events.send(Holds(None)), "read by nothing");
    assert!(!events.ended(), "nor ended");
}

/// A thread waiting for the next is woken as another sends it.
#[test]
fn a_wait_is_woken_by_an_event_sent_from_another_thread() {
    let (events, mut receiver) = events();
    let (go, going) = mpsc::channel();
    let sending = thread::spawn(move || {
        going.recv().unwrap();
        assert!(events.send("playing"));
        events
    });
    go.send(()).unwrap();
    assert_eq!(wait(&mut receiver), Some("playing"));
    drop(sending.join().unwrap());
}

/// After the last, a wait ends with none; so does one under way as
/// nothing is left to send them.
#[test]
fn a_wait_ends_with_none_after_the_last_or_as_nothing_is_left_to_send() {
    let (sending, mut receiver) = events();
    assert!(sending.send(1));
    assert!(sending.last(2));
    assert_eq!(wait(&mut receiver), Some(1));
    assert_eq!(wait(&mut receiver), Some(2));
    assert_eq!(wait(&mut receiver), None);

    let (events, mut receiver) = events::<u32>();
    let (go, going) = mpsc::channel();
    let ending = thread::spawn(move || {
        going.recv().unwrap();
        drop(events);
    });
    go.send(()).unwrap();
    assert_eq!(wait(&mut receiver), None, "woken as they end");
    ending.join().unwrap();
}

/// Waiting for one lets go of those before it, not after; if it never
/// comes, the wait ends with the events.
#[test]
fn waiting_for_one_lets_go_of_those_before_it_and_ends_with_them() {
    let (events, mut receiver) = events();
    for n in 1..=5 {
        assert!(events.send(n));
    }
    assert!(events.last(6));
    assert_eq!(wait_for(&mut receiver, |&n| n % 2 == 0), Some(2));
    assert_eq!(wait(&mut receiver), Some(3), "those after it kept");
    assert_eq!(wait_for(&mut receiver, |&n| n > 6), None);
    assert_eq!(read(&mut receiver), [0; 0], "all let go of");
}

/// Ended without a last event, what waits is still heard, and nothing sent
/// after.
#[test]
fn events_ended_without_a_last_one_are_heard_to_the_end() {
    let (events, mut heard) = events();
    assert!(events.send(1));
    let other = events.clone();
    events.end();
    assert!(events.ended() && other.ended());
    assert!(!other.send(2) && !other.last(3));
    assert_eq!(wait(&mut heard), Some(1));
    assert_eq!(wait(&mut heard), None);

    // Who waits hears of the end.
    let (events, mut heard) = super::events::<u8>();
    std::thread::scope(|scope| {
        let waits = scope.spawn(|| wait(&mut heard));
        events.end();
        assert_eq!(waits.join().unwrap(), None);
    });
}

/// A source that sends alone and looks before it does loses nothing.
#[test]
fn a_source_can_tell_whether_there_is_room() {
    let (events, mut receiver) = events();
    assert!(!events.is_full());
    for n in 0..MAX_WAITING {
        assert!(!events.is_full());
        assert!(events.send(n));
    }
    assert!(events.is_full());
    assert_eq!(receiver.try_recv(), Ok(0));
    assert!(!events.is_full(), "room for one");
}

/// Waited for till a time, an event is there as it's sent, and not once the
/// clock is there first; the events ending is told apart from that.
#[test]
fn an_event_is_waited_for_till_its_time_is_up() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let until = start + Duration::from_secs(5);
    let (events, mut receiver) = events();
    assert!(events.send(1));
    assert_eq!(receiver.recv_until(start, &clock), Ok(1), "one is there");
    assert_eq!(
        receiver.recv_until(start, &clock),
        Err(RecvTimeoutError::Timeout),
        "no time at all"
    );
    let wait = |mut receiver: Receiver<u32>| {
        let clock = clock.clone();
        thread::spawn(move || (receiver.recv_until(until, &clock), receiver))
    };
    let waiting = wait(receiver);
    clock.until_waiting(1);
    assert!(events.send(2));
    let (came, receiver) = waiting.join().unwrap();
    assert_eq!(came, Ok(2));

    let waiting = wait(receiver);
    clock.until_waiting(1);
    clock.step(Duration::from_secs(4));
    clock.until_waiting(1);
    clock.step(Duration::from_secs(1));
    let (came, mut receiver) = waiting.join().unwrap();
    assert_eq!(came, Err(RecvTimeoutError::Timeout));

    drop(events);
    let over = receiver.recv_until(until + Duration::from_secs(5), &clock);
    assert_eq!(over, Err(RecvTimeoutError::Disconnected));
}

/// A task that waits to be woken for the next event is woken once another
/// wait on the same events is over, as that took its place, though it took
/// the event too.
#[test]
fn a_wait_till_a_time_wakes_who_waited_before_it() {
    struct Count(AtomicUsize);
    impl Wake for Count {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }
    let woken = Arc::new(Count(AtomicUsize::new(0)));
    let waker = Waker::from(Arc::clone(&woken));
    let (events, mut receiver) = events::<u32>();
    let poll = |receiver: &mut Receiver<u32>| receiver.poll(&Context::from_waker(&waker));
    assert!(poll(&mut receiver).is_pending());
    let none = receiver.recv_until(Instant::now(), &Clock::system());
    assert_eq!(none, Err(RecvTimeoutError::Timeout));
    assert_eq!(woken.0.load(Ordering::Relaxed), 1, "to look again");
    assert!(poll(&mut receiver).is_pending());
    assert!(events.send(1));
    assert_eq!(woken.0.load(Ordering::Relaxed), 2);
}

/// Those outdated go wherever they wait, and the new one is the last, so
/// what came between them is still in order. There's room again for as many.
#[test]
fn an_event_takes_the_place_of_those_it_outdates() {
    let (events, mut receiver) = events();
    let is_small = |event: &usize| *event < 10;
    for event in [1, 20, 2, 30] {
        assert!(events.send(event));
    }
    assert!(events.replace(3, is_small));
    assert_eq!(read(&mut receiver), [20, 30, 3]);

    for event in 0..MAX_WAITING {
        assert!(events.send(100 + event));
    }
    assert!(!events.replace(4, is_small), "none is outdated");
    assert!(events.replace(5, |event| *event == 100));
    let left = read(&mut receiver);
    assert_eq!((left.len(), left.last()), (MAX_WAITING, Some(&5)));
    drop(receiver);
    assert!(!events.replace(6, is_small), "nothing reads it");
}

/// Its sender learns that nothing more is taken, and what was sent before is
/// still there to be read, after which nothing comes.
#[test]
fn closed_it_takes_no_more_and_whats_there_is_still_read() {
    let (events, mut receiver) = events();
    assert!(events.send(1));
    receiver.close();
    assert!(!events.send(2));
    assert!(!events.last(3));
    assert_eq!(wait(&mut receiver), Some(1));
    assert_eq!(wait(&mut receiver), None);
    assert_eq!(receiver.try_recv(), Err(TryRecvError::Disconnected));
}
