use std::sync::{Arc, mpsc};
use std::thread;

use super::*;

/// Longer than any test runs: what waits this long is woken, or the test
/// never ends.
const LONG: Duration = Duration::from_secs(3600);

/// A thread waiting on a value is woken by each change made to it, looks
/// at it again, and waits on till what it waits for holds.
#[test]
fn a_wait_is_woken_by_each_change_and_ends_only_once_ready() {
    let watched = Arc::new(Watched::new(0));
    // What the waiting thread looked at, each look itself watched.
    let seen = Arc::new(Watched::new(Vec::new()));
    let waiting = {
        let (watched, seen) = (Arc::clone(&watched), Arc::clone(&seen));
        thread::spawn(move || {
            *watched.wait_until(|&value| {
                seen.lock().push(value);
                value == 2
            })
        })
    };
    // Each change made once it waits: it looks while it holds the value.
    for value in [1, 2] {
        seen.wait_until(|seen| seen.last() == Some(&(value - 1)));
        *watched.lock() = value;
    }
    assert_eq!(waiting.join().unwrap(), 2);
    // Woken for nothing, as a thread may be, it looks again at the same.
    let mut seen = seen.lock();
    seen.dedup();
    assert_eq!(*seen, [0, 1, 2], "not over at 1");
}

#[test]
fn a_wait_for_what_holds_already_ends_at_once() {
    let watched = Watched::new(5);
    assert_eq!(*watched.wait_until(|&value| value == 5), 5);
    *watched.lock() += 1;
    assert_eq!(*watched.wait_until(|&value| value > 5), 6);
}

/// A thread waiting a long tick is woken as it's told to stop.
#[test]
fn a_stop_wakes_a_thread_waiting_however_long_its_tick() {
    let stop = Arc::new(Stop::default());
    let (waits, waiting) = mpsc::channel();
    let thread = {
        let stop = Arc::clone(&stop);
        thread::spawn(move || {
            waits.send(()).unwrap();
            stop.wait(LONG)
        })
    };
    waiting.recv().unwrap();
    stop.stop();
    assert!(thread.join().unwrap(), "told to stop");
    assert!(stop.stopped());
}

#[test]
fn told_to_stop_first_a_wait_ends_at_once_and_untold_it_doesnt_say_stop() {
    let stop = Stop::default();
    assert!(!stop.stopped());
    assert!(!stop.wait(Duration::ZERO), "its tick over, untold");
    stop.stop();
    assert!(stop.wait(LONG));
    assert!(stop.stopped());
}
