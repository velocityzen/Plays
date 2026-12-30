use std::sync::Arc;

use super::*;
use crate::sync::Stop;

#[test]
fn a_stepped_clock_reads_where_it_was_stepped_to_and_its_clones_with_it() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let other = clock.clone();
    assert_eq!(clock.now(), start);
    assert_eq!(clock.now(), start, "not on by itself");
    clock.step(Duration::from_millis(300));
    assert_eq!(clock.now(), start + Duration::from_millis(300));
    other.step(Duration::from_millis(200));
    assert_eq!(clock.now(), start + Duration::from_millis(500));
    assert_eq!(other.now(), clock.now());
}

/// The system's, the default too, goes on of its own, and stepping it
/// does nothing.
#[test]
fn the_systems_clock_reads_the_systems_time_and_isnt_stepped() {
    for clock in [Clock::system(), Clock::default()] {
        let before = Instant::now();
        clock.step(Duration::from_secs(3600));
        let read = clock.now();
        let after = Instant::now();
        assert!(before <= read && read <= after, "{read:?}");
    }
}

/// Longer than any test runs: what waits this long is woken, or the test
/// never ends.
const LONG: Duration = Duration::from_secs(3600);

/// A thread waiting on a stepped clock waits till it's stepped as far as
/// it waits for: stepped short of that, it waits on.
#[test]
fn a_thread_waiting_on_a_stepped_clock_goes_on_once_stepped_there() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let stop = Arc::new(Stop::default());
    let waiting = {
        let (clock, stop) = (clock.clone(), Arc::clone(&stop));
        std::thread::spawn(move || clock.wait_until(start + Duration::from_millis(300), &stop))
    };
    clock.until_waiting(1);
    clock.step(Duration::from_millis(200));
    assert_eq!(clock.waiting(), 1, "short of it, it waits on");
    assert!(!waiting.is_finished());
    clock.step(Duration::from_millis(100));
    assert!(!waiting.join().unwrap(), "not told to stop");
    assert_eq!(clock.waiting(), 0);
}

/// Told to stop, a thread waiting on a stepped clock goes on once it's
/// woken, however far it waits for.
#[test]
fn a_thread_told_to_stop_goes_on_once_the_stepped_clock_wakes_it() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let stop = Arc::new(Stop::default());
    let waiting = {
        let (clock, stop) = (clock.clone(), Arc::clone(&stop));
        std::thread::spawn(move || clock.wait_until(start + LONG, &stop))
    };
    clock.until_waiting(1);
    stop.stop();
    clock.wake();
    assert!(waiting.join().unwrap(), "told to stop");
    assert_eq!(clock.now(), start, "not stepped");
}

/// On the system's clock, a time past waits for nothing, and a wait told
/// to stop ends at once; nothing waits on it to be counted.
#[test]
fn the_systems_clock_waits_for_no_time_past_nor_once_told_to_stop() {
    let clock = Clock::system();
    let stop = Stop::default();
    let past = Instant::now();
    assert!(!clock.wait_until(past, &stop), "untold");
    clock.sleep_until(past);
    stop.stop();
    assert!(clock.wait_until(Instant::now() + LONG, &stop));
    assert_eq!(clock.waiting(), 0);
    clock.until_waiting(0);
    clock.wake();
}

/// A thread sleeping on a stepped clock goes on once it's stepped there;
/// for a time it reads already, it doesn't wait, and isn't counted.
#[test]
fn a_thread_sleeping_on_a_stepped_clock_goes_on_once_stepped_there() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    clock.sleep_until(start);
    assert_eq!(clock.waiting(), 0, "not waiting for a time it reads");
    let sleeping = {
        let clock = clock.clone();
        std::thread::spawn(move || clock.sleep_until(start + Duration::from_millis(300)))
    };
    clock.until_waiting(1);
    clock.step(Duration::from_millis(200));
    assert_eq!(clock.waiting(), 1, "short of it, it sleeps on");
    clock.step(Duration::from_millis(100));
    sleeping.join().unwrap();
    assert_eq!(clock.waiting(), 0);
}

/// A receiver waiting on a stepped clock takes a message as it's sent,
/// however far the clock is from where its wait ends.
#[test]
fn a_receiver_waiting_on_a_stepped_clock_takes_a_message_as_its_sent() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let (sender, receiver) = channel(&clock);
    let waiting = std::thread::spawn(move || receiver.recv_within(LONG));
    clock.until_waiting(1);
    sender.send(5).unwrap();
    assert_eq!(waiting.join().unwrap(), Ok(5));
    assert_eq!(clock.waiting(), 0);
    assert_eq!(clock.now(), start, "not stepped");
}

/// A thread that a stepped clock woke is waited for till it waits again:
/// what it does with each message is done by then.
#[test]
fn a_thread_woken_is_waiting_only_once_its_done() {
    let clock = Clock::stepped(Instant::now());
    let (sender, receiver) = channel(&clock);
    let done = Arc::new(Watched::new(0));
    let waiting = {
        let done = Arc::clone(&done);
        std::thread::spawn(move || {
            while let Ok(message) = receiver.recv_within(LONG) {
                std::thread::yield_now();
                *done.lock() = message;
            }
        })
    };
    for message in 1..=100 {
        clock.until_waiting(1);
        sender.send(message).unwrap();
        clock.until_waiting(1);
        assert_eq!(*done.lock(), message);
        // Stepped short of its wait, it looks, and waits on.
        clock.step(Duration::from_millis(1));
        clock.until_waiting(1);
        assert_eq!(clock.waiting(), 1);
    }
    drop(sender);
    waiting.join().unwrap();
    assert_eq!(clock.waiting(), 0);
}

/// Stepped short of where its wait ends, a receiver with nothing sent it
/// waits on; stepped there, it gives up.
#[test]
fn a_receiver_waiting_on_a_stepped_clock_gives_up_once_stepped_as_far() {
    let clock = Clock::stepped(Instant::now());
    let (_sender, receiver) = channel::<u8>(&clock);
    let waiting = std::thread::spawn(move || receiver.recv_within(Duration::from_millis(300)));
    clock.until_waiting(1);
    clock.step(Duration::from_millis(200));
    assert_eq!(clock.waiting(), 1, "short of it, it waits on");
    assert!(!waiting.is_finished());
    clock.step(Duration::from_millis(100));
    assert_eq!(waiting.join().unwrap(), Err(RecvTimeoutError::Timeout));
}

/// A receiver stepped short of where its wait ends, or woken with nothing
/// sent, looks again in the one wait it's in: it counts among those waiting
/// all the while, so whoever counts them right after a step finds it.
#[test]
fn a_receiver_that_looks_again_is_counted_waiting_all_the_while() {
    let clock = Clock::stepped(Instant::now());
    let (sender, receiver) = channel(&clock);
    let waiting = std::thread::spawn(move || receiver.recv_within(LONG));
    let ended = || clock.stepped.as_ref().unwrap().lock().ended;
    clock.until_waiting(1);
    clock.step(Duration::from_millis(1));
    clock.until_waiting(1);
    assert_eq!(ended(), 0, "stepped");
    clock.wake();
    clock.until_waiting(1);
    assert_eq!(ended(), 0, "woken");
    sender.send(5).unwrap();
    assert_eq!(waiting.join().unwrap(), Ok(5));
    assert_eq!(ended(), 1, "once it has what was sent");
}

/// A wait from a time read before goes as far past that time: stepped
/// there since, it gives up at once; short of it, it waits on, and takes
/// what's sent.
#[test]
fn a_receiver_waiting_from_a_time_read_before_misses_no_step_since() {
    let start = Instant::now();
    let clock = Clock::stepped(start);
    let (sender, receiver) = channel(&clock);
    let tick = Duration::from_millis(10);
    clock.step(tick);
    assert_eq!(
        receiver.recv_within_from(start, tick),
        Err(RecvTimeoutError::Timeout),
        "stepped past since"
    );
    assert_eq!(clock.waiting(), 0, "not waiting for a time it reads");
    let waiting = std::thread::spawn(move || receiver.recv_within_from(start, tick * 2));
    clock.until_waiting(1);
    sender.send(7).unwrap();
    assert_eq!(waiting.join().unwrap(), Ok(7));
}

/// What was sent before the senders went is taken first; a receiver
/// waiting on a stepped clock after is woken as the last goes, and told
/// so.
#[test]
fn a_receiver_waiting_on_a_stepped_clock_is_told_once_the_senders_are_gone() {
    let clock = Clock::stepped(Instant::now());
    let (sender, receiver) = channel(&clock);
    let other = sender.clone();
    sender.send(1).unwrap();
    drop(sender);
    assert_eq!(receiver.recv_within(LONG), Ok(1));
    let waiting = std::thread::spawn(move || receiver.recv_within(LONG));
    clock.until_waiting(1);
    drop(other);
    assert_eq!(waiting.join().unwrap(), Err(RecvTimeoutError::Disconnected));
}

/// A bounded channel turns down what it has no room for, and wakes a
/// receiver waiting on a stepped clock with what it has; with the
/// receiver gone, it takes nothing.
#[test]
fn a_bounded_channel_turns_down_what_it_has_no_room_for() {
    let clock = Clock::stepped(Instant::now());
    let (sender, receiver) = sync_channel(2, &clock);
    assert_eq!(sender.try_send(1), Ok(()));
    assert_eq!(sender.try_send(2), Ok(()));
    assert_eq!(sender.try_send(3), Err(TrySendError::Full(3)));
    assert_eq!(receiver.try_iter().collect::<Vec<_>>(), [1, 2]);
    let waiting = std::thread::spawn(move || (receiver.recv_within(LONG), receiver));
    clock.until_waiting(1);
    assert_eq!(sender.try_send(4), Ok(()));
    let (taken, receiver) = waiting.join().unwrap();
    assert_eq!(taken, Ok(4));
    drop(receiver);
    assert_eq!(sender.try_send(5), Err(TrySendError::Disconnected(5)));
}

/// On the system's clock, what was sent is taken at once, a wait of no
/// time for nothing gives up at once, and with the senders gone it's told
/// so.
#[test]
fn on_the_systems_clock_a_channel_takes_what_was_sent_and_waits_no_time_for_none() {
    let (sender, receiver) = channel(&Clock::system());
    sender.send(1).unwrap();
    assert_eq!(receiver.recv_within(Duration::ZERO), Ok(1));
    assert_eq!(receiver.try_recv(), Err(TryRecvError::Empty));
    assert_eq!(
        receiver.recv_within(Duration::ZERO),
        Err(RecvTimeoutError::Timeout)
    );
    drop(sender);
    assert_eq!(
        receiver.recv_within(LONG),
        Err(RecvTimeoutError::Disconnected)
    );
}
