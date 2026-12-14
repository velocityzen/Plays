use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use super::*;

/// Nudged while something else holds the clock, the mixer goes on
/// without it: done while it's still held, however slow the machine.
#[test]
fn the_mixer_never_waits_for_the_clock() {
    let clock = Arc::new(Clock::new());
    clock.start();
    let held = clock.inner.lock();
    let (done, nudged) = mpsc::channel();
    thread::spawn({
        let clock = clock.clone();
        move || {
            clock.sync(5.0, Instant::now());
            done.send(clock.try_now()).unwrap();
        }
    });
    let now = nudged.recv_timeout(Duration::from_secs(10));
    drop(held);
    let now = now.expect("waited for the clock");
    assert_eq!(now, None, "no time to tell while it's held");
    assert!(clock.now() < 1.0, "the nudge it skipped");
    clock.sync(5.0, Instant::now());
    assert!((clock.now() - 5.0).abs() < 0.01, "and the next one");
}

#[test]
fn a_clock_at_a_rate_runs_that_many_media_seconds_a_second() {
    let clock = Clock::new();
    clock.set(10.0);
    clock.start();
    clock.set_rate(2.0);
    let inner = clock.inner.lock();
    let anchor = inner.anchor.expect("it runs on");
    assert!((inner.base - 10.0).abs() < 0.01, "it keeps its time");
    let later = inner.at(anchor, anchor + Duration::from_secs(3));
    assert!((later - (inner.base + 6.0)).abs() < 1e-9, "at {later}");
}

#[test]
fn a_rate_set_while_paused_is_kept_for_when_it_runs() {
    let clock = Clock::new();
    clock.set(4.0);
    assert_eq!(clock.rate(), 1.0);
    clock.set_rate(0.5);
    assert_eq!(clock.now(), 4.0);
    assert_eq!(clock.rate(), 0.5);
    assert!(clock.inner.lock().anchor.is_none(), "still paused");
    clock.start();
    assert_eq!(clock.rate(), 0.5);
    let inner = clock.inner.lock();
    let anchor = inner.anchor.unwrap();
    let later = inner.at(anchor, anchor + Duration::from_secs(2));
    assert!((later - 5.0).abs() < 1e-9, "at {later}");
}

#[test]
fn the_mixer_nudges_a_clock_at_a_rate_only_off_that_rate() {
    let clock = Clock::new();
    clock.start();
    clock.set_rate(2.0);
    let (anchor, base) = {
        let inner = clock.inner.lock();
        (inner.anchor.unwrap(), inner.base)
    };
    // Heard a second on where twice the speed has it: nothing to nudge.
    let at = anchor + Duration::from_secs(1);
    clock.sync(base + 2.0, at);
    let inner = clock.inner.lock();
    assert!((inner.base - (base + 2.0)).abs() < 1e-9);
    assert_eq!(inner.anchor, Some(at));
}

#[test]
fn it_runs_fast_only_running_faster_than_the_medias_own_speed() {
    let clock = Clock::new();
    clock.set_rate(4.0);
    assert!(!clock.runs_fast(), "paused");
    clock.start();
    assert!(clock.runs_fast());
    for rate in [1.0, 0.5] {
        clock.set_rate(rate);
        assert!(!clock.runs_fast(), "at {rate}");
    }
    clock.set_rate(2.0);
    assert!(clock.runs_fast());
    clock.pause();
    assert!(!clock.runs_fast(), "paused again");
}

#[test]
fn after_a_while_it_reads_as_far_on_as_it_runs_and_paused_where_it_is() {
    let clock = Clock::new();
    clock.set(3.0);
    assert_eq!(clock.after(Duration::from_secs(5)), 3.0, "paused");
    clock.set_rate(2.0);
    clock.start();
    let later = clock.after(Duration::from_secs(1));
    assert!((5.0..5.1).contains(&later), "{later}");
}

#[test]
fn at_a_moment_it_reads_as_far_on_as_it_runs_by_then_and_paused_where_it_is() {
    let clock = Clock::new();
    clock.set(3.0);
    let now = Instant::now();
    assert_eq!(clock.at(now + Duration::from_secs(5)), 3.0, "paused");
    clock.set_rate(2.0);
    clock.start();
    let anchor = clock.inner.lock().anchor.expect("it runs");
    let later = clock.at(anchor + Duration::from_millis(500));
    assert!((later - 4.0).abs() < 1e-9, "{later}");
    let before = anchor.checked_sub(Duration::from_secs(1)).unwrap();
    assert_eq!(clock.at(before), 3.0, "before it started, where it was");
}

#[test]
fn stepped_it_reads_the_time_it_is_stepped_to_not_the_systems() {
    let clock = Clock::new();
    let start = Instant::now();
    let after = |ms| start + Duration::from_millis(ms);
    clock.step_to(start);
    clock.set(10.0);
    clock.start();
    clock.step_to(after(500));
    assert_eq!(clock.now(), 10.5);
    clock.set_rate(2.0);
    clock.step_to(after(750));
    assert_eq!(clock.now(), 11.0);
    assert_eq!(clock.after(Duration::from_millis(250)), 11.5);
    clock.pause();
    clock.step_to(after(5000));
    assert_eq!(clock.now(), 11.0);
}

#[test]
fn stepped_back_it_reads_where_it_started_not_before() {
    let clock = Clock::new();
    let start = Instant::now();
    clock.step_to(start);
    clock.set(3.0);
    clock.start();
    clock.step_to(start - Duration::from_millis(500));
    assert_eq!(clock.now(), 3.0);
}
