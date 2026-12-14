use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use super::*;

/// Whether what `alarm` was given has been called, and how to mark it.
fn waker() -> (Arc<AtomicBool>, impl FnOnce() + Send + 'static) {
    let woken = Arc::new(AtomicBool::new(false));
    let marks = Arc::clone(&woken);
    (woken, move || marks.store(true, Ordering::SeqCst))
}

#[test]
fn the_systems_clock_is_the_systems_and_its_waits_end_by_their_timeouts() {
    let clock = Clock::System;
    let before = Instant::now();
    let now = clock.now();
    let after = Instant::now();
    assert!(before <= now && now <= after);
    let at = clock.after(Duration::from_secs(3600));
    let left = clock.left(at).expect("a timeout");
    assert!(left > Duration::from_secs(3599) && left <= Duration::from_secs(3600));
    assert_eq!(clock.left(before), Some(Duration::ZERO), "past");
    let (woken, wake) = waker();
    let _alarm = clock.alarm(before, wake);
    assert!(!woken.load(Ordering::SeqCst), "its timeout ends the wait");
}

#[test]
fn a_wait_past_a_century_is_taken_as_one() {
    let clock = Clock::stepped();
    let century = Duration::from_secs(100 * 365 * 24 * 60 * 60);
    assert_eq!(clock.after(Duration::MAX), clock.now() + century);
    assert_eq!(
        clock.after(Duration::from_secs(1)),
        clock.now() + Duration::from_secs(1)
    );
}

#[test]
fn a_stepped_clock_stands_still_until_stepped() {
    let clock = Clock::stepped();
    let started = clock.now();
    assert_eq!(clock.now(), started);
    assert_eq!(clock.started(), started);
    clock.step(Duration::from_millis(250));
    assert_eq!(clock.now(), started + Duration::from_millis(250));
    assert_eq!(clock.stepped_by(), Duration::from_millis(250));
    clock.step_to(started);
    assert_eq!(
        clock.now(),
        started + Duration::from_millis(250),
        "never back"
    );
    // Its waits have no timeout: stepping it ends them.
    let at = clock.after(Duration::from_secs(1));
    assert_eq!(clock.left(at), None);
    clock.step_to(at);
    assert_eq!(clock.left(at), Some(Duration::ZERO));
}

#[test]
fn an_alarm_wakes_as_its_time_comes_soonest_first_and_not_before() {
    let clock = Clock::stepped();
    let start = clock.now();
    let (order, heard) = mpsc::channel();
    let _alarms: Vec<Alarm> = [3, 1, 2]
        .into_iter()
        .map(|seconds| {
            let order = order.clone();
            clock.alarm(start + Duration::from_secs(seconds), move || {
                order.send(seconds).unwrap();
            })
        })
        .collect();
    assert_eq!(clock.soonest_alarm(), Some(start + Duration::from_secs(1)));
    clock.step(Duration::from_millis(999));
    assert_eq!(heard.try_recv().ok(), None, "short of its time");
    clock.step(Duration::from_secs(2));
    assert_eq!(
        heard.try_iter().collect::<Vec<_>>(),
        [1, 2],
        "those due, in turn"
    );
    assert_eq!(clock.soonest_alarm(), Some(start + Duration::from_secs(3)));
    clock.step(Duration::from_secs(1));
    assert_eq!(heard.try_recv().ok(), Some(3));
    assert_eq!(clock.soonest_alarm(), None, "none left");

    let (woken, wake) = waker();
    let _alarm = clock.alarm(start, wake);
    assert!(woken.load(Ordering::SeqCst), "one past wakes at once");
}

#[test]
fn an_alarm_dropped_as_its_wait_ends_wakes_nothing() {
    let clock = Clock::stepped();
    let (woken, wake) = waker();
    let alarm = clock.alarm(clock.after(Duration::from_secs(1)), wake);
    let (kept, keeps) = waker();
    let _kept = clock.alarm(clock.after(Duration::from_secs(2)), keeps);
    drop(alarm);
    assert_eq!(
        clock.soonest_alarm(),
        Some(clock.started() + Duration::from_secs(2))
    );
    clock.step(Duration::from_secs(2));
    assert!(!woken.load(Ordering::SeqCst), "not waited for");
    assert!(kept.load(Ordering::SeqCst), "the one kept");
}
