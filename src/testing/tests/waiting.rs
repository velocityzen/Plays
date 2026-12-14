use std::sync::Arc;
use std::thread;

use super::*;

#[test]
fn a_held_gate_keeps_each_thread_till_its_let_through() {
    let gate = Arc::new(Gate::held());
    let passing: Vec<_> = (0..3)
        .map(|_| {
            let gate = gate.clone();
            thread::spawn(move || gate.pass())
        })
        .collect();
    gate.until_waiting(3);
    assert_eq!(gate.passed(), 0);
    // One at a time.
    gate.let_through(1);
    gate.until_passed(1);
    assert_eq!((gate.waiting(), gate.passed()), (2, 1));
    // Then the rest, and any after.
    gate.open();
    for thread in passing {
        thread.join().unwrap();
    }
    gate.pass();
    assert_eq!((gate.waiting(), gate.passed()), (0, 4));
}

#[test]
fn a_gate_never_held_lets_each_through_at_once() {
    let gate = Gate::default();
    gate.pass();
    gate.pass();
    assert_eq!(gate.passed(), 2);
    // Let through while open, it stays open.
    gate.let_through(1);
    gate.pass();
    assert_eq!(gate.passed(), 3);
}

#[test]
fn news_waited_for_comes_with_the_ring_that_brings_it() {
    let news = Arc::new(News::default());
    let count = Arc::new(parking_lot::Mutex::new(0));
    let ringing = {
        let (news, count) = (news.clone(), count.clone());
        thread::spawn(move || {
            for _ in 0..5 {
                *count.lock() += 1;
                news.ring();
            }
        })
    };
    news.until(|| *count.lock() == 5);
    ringing.join().unwrap();
    assert_eq!(news.seen(), 5);
    // Already there, it waits for nothing.
    news.until(|| true);
}

#[test]
fn a_thread_coming_to_a_shut_gate_panics_and_so_does_a_wait_at_it_till_it_opens() {
    let gate = Arc::new(Gate::held());
    gate.shut();
    let coming = {
        let gate = gate.clone();
        thread::spawn(move || gate.pass())
    };
    assert!(coming.join().is_err(), "came");
    let waiting = {
        let gate = gate.clone();
        thread::spawn(move || gate.until_waiting(1))
    };
    assert!(waiting.join().is_err(), "waited for one");
    assert_eq!(gate.passed(), 0);
    gate.open();
    gate.pass();
    assert_eq!(gate.passed(), 1);
}

#[test]
fn a_gate_a_thread_is_kept_from_lets_the_others_through() {
    let gate = Arc::new(Gate::default());
    gate.keep_this_thread_out();
    let other = {
        let gate = gate.clone();
        thread::spawn(move || gate.pass())
    };
    other.join().unwrap();
    assert_eq!(gate.passed(), 1);
    let here = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| gate.pass()));
    assert!(here.is_err(), "kept out");
    assert_eq!(gate.passed(), 1);
}

#[test]
fn a_held_gate_lets_the_thread_let_by_pass_and_holds_the_others() {
    let gate = Arc::new(Gate::held());
    gate.let_this_thread_by();
    gate.pass();
    gate.pass();
    assert_eq!((gate.waiting(), gate.passed()), (0, 0), "passed uncounted");
    let other = {
        let gate = gate.clone();
        thread::spawn(move || gate.pass())
    };
    gate.until_waiting(1);
    gate.pass();
    assert_eq!(
        (gate.waiting(), gate.passed()),
        (1, 0),
        "the other still held"
    );
    gate.let_through(1);
    other.join().unwrap();
    assert_eq!(gate.passed(), 1);
}
