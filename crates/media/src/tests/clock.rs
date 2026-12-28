use std::sync::Arc;
use std::time::Duration;

use super::*;

/// Nudged while something else holds the clock, the mixer goes on
/// without it: done while it's still held, however slow the machine.
#[test]
fn the_mixer_never_waits_for_the_clock() {
    let clock = Arc::new(Clock::new());
    clock.start();
    let now = crate::tests::read_while_held(&clock.inner, || {
        clock.sync(5.0, 1.0, Instant::now());
        clock.try_now()
    });
    assert_eq!(now, None, "no time to tell while it's held");
    assert!(clock.now() < 1.0, "the nudge it skipped");
    clock.sync(5.0, 1.0, Instant::now());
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
    clock.sync(base + 2.0, 2.0, at);
    let inner = clock.inner.lock();
    assert!((inner.base - (base + 2.0)).abs() < 1e-9);
    assert_eq!(inner.anchor, Some(at));
}

/// In a pause that is skipped, the clock runs faster than its player plays. A
/// new speed of the player ends that.
#[test]
fn it_runs_as_fast_as_the_mixer_says_and_its_rate_stays_its_players() {
    let time = Time::stepped(Instant::now());
    let clock = Clock::on(time.clone());
    clock.start();
    let runs = |clock: &Clock| {
        let from = clock.now();
        time.step(Duration::from_millis(500));
        (
            clock.rate(),
            clock.pace(),
            clock.runs_fast(),
            clock.now() - from,
        )
    };
    assert_eq!(runs(&clock), (1.0, 1.0, false, 0.5));
    clock.sync(clock.now(), 4.0, time.now());
    assert_eq!(runs(&clock), (1.0, 4.0, true, 2.0));
    clock.try_set_pace(1.0);
    assert_eq!(runs(&clock), (1.0, 1.0, false, 0.5));
    clock.try_set_pace(4.0);
    clock.set_rate(0.5);
    assert_eq!(runs(&clock), (0.5, 0.5, false, 0.25));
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
fn on_a_stepped_time_it_reads_the_time_stepped_to_not_the_systems() {
    let start = Instant::now();
    let time = Time::stepped(start);
    let clock = Clock::on(time.clone());
    clock.set(10.0);
    clock.start();
    time.step(Duration::from_millis(500));
    assert_eq!(clock.now(), 10.5);
    clock.set_rate(2.0);
    time.step(Duration::from_millis(250));
    assert_eq!(clock.now(), 11.0);
    assert_eq!(clock.after(Duration::from_millis(250)), 11.5);
    clock.pause();
    time.step_to(start + Duration::from_secs(5));
    assert_eq!(clock.now(), 11.0);
}

#[test]
fn stepped_back_it_reads_where_it_started_not_before() {
    let start = Instant::now();
    let time = Time::stepped(start);
    let clock = Clock::on(time.clone());
    clock.set(3.0);
    clock.start();
    time.step_to(start - Duration::from_millis(500));
    assert_eq!(clock.now(), 3.0);
}

#[test]
fn told_how_far_to_run_it_holds_there_and_goes_on_from_there_once_told_further() {
    let time = Time::stepped(Instant::now());
    let clock = Clock::on(time.clone());
    clock.set(1.0);
    clock.start();
    clock.run_until(Some(1.5));
    time.step(Duration::from_millis(250));
    assert_eq!(clock.now(), 1.25);
    time.step(Duration::from_secs(2));
    assert_eq!(clock.now(), 1.5, "it holds");
    assert!(clock.is_running(), "till told further");
    clock.run_until(Some(3.0));
    assert_eq!(clock.now(), 1.5, "from where it held");
    time.step(Duration::from_millis(500));
    assert_eq!(clock.now(), 2.0);
    // Told further on its way, it runs on as it did.
    clock.run_until(Some(2.25));
    time.step(Duration::from_millis(125));
    assert_eq!(clock.now(), 2.125);
    // As far as it runs.
    clock.run_until(None);
    time.step(Duration::from_secs(4));
    assert_eq!(clock.now(), 6.125);
}

#[test]
fn told_to_run_to_a_time_it_is_past_it_holds_where_it_is_and_a_seek_moves_it() {
    let time = Time::stepped(Instant::now());
    let clock = Clock::on(time.clone());
    clock.set(2.0);
    clock.start();
    time.step(Duration::from_millis(500));
    clock.run_until(Some(1.0));
    assert_eq!(clock.now(), 2.5, "not back");
    time.step(Duration::from_secs(1));
    assert_eq!(clock.now(), 2.5);
    // Paused as it holds, it's there still.
    clock.pause();
    clock.run_until(None);
    assert_eq!(clock.now(), 2.5);
    clock.start();
    time.step(Duration::from_millis(250));
    assert_eq!(clock.now(), 2.75);
    clock.run_until(Some(8.0));
    clock.set(7.5);
    time.step(Duration::from_secs(1));
    assert_eq!(clock.now(), 8.0);
}

#[test]
#[should_panic(expected = "only a stepped time steps")]
fn the_systems_time_isnt_stepped() {
    Time::System.step(Duration::from_millis(1));
}

/// Counts the times it's woken.
#[derive(Default)]
struct Woken(std::sync::atomic::AtomicUsize);

impl Wake for Woken {
    fn wake(&self) {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}

impl Woken {
    fn times(&self) -> usize {
        self.0.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[test]
fn a_stepped_time_wakes_those_waiting_on_it_each_step_while_they_are_kept() {
    let time = Time::stepped(Instant::now());
    let (kept, gone) = (Arc::new(Woken::default()), Arc::new(Woken::default()));
    for woken in [&kept, &gone] {
        let waiting: Arc<dyn Wake> = woken.clone();
        time.register_wake(Arc::downgrade(&waiting));
    }
    time.step(Duration::from_millis(10));
    assert_eq!((kept.times(), gone.times()), (1, 1));
    // Let go of, it's no longer kept by the time it waited on.
    let gone = {
        let weak = Arc::downgrade(&gone);
        drop(gone);
        weak
    };
    time.step(Duration::from_millis(10));
    assert_eq!(kept.times(), 2);
    assert!(gone.upgrade().is_none());
    // Its copies are the same time, and step it.
    time.clone().step(Duration::from_millis(10));
    assert_eq!(kept.times(), 3);
}

#[gpui::test]
fn a_test_moving_an_executors_clock_wakes_those_waiting_on_its_time_not_the_systems(
    cx: &mut gpui::TestAppContext,
) {
    let executor = cx.executor();
    let (on_it, on_system) = (Arc::new(Woken::default()), Arc::new(Woken::default()));
    let waiting: Arc<dyn Wake> = on_it.clone();
    Time::Executor(executor).register_wake(Arc::downgrade(&waiting));
    let waiting: Arc<dyn Wake> = on_system.clone();
    Time::System.register_wake(Arc::downgrade(&waiting));
    executor_moved();
    assert!(on_it.times() >= 1);
    assert_eq!(on_system.times(), 0);
}

/// What work costs is read from the system's clock on a UI executor's
/// time: a test moving that time on says nothing of what work takes. On
/// a stepped time, it costs as far as the test steps it.
#[gpui::test]
fn work_costs_what_it_takes_on_an_executors_time_and_what_is_stepped_on_a_stepped_one(
    cx: &mut gpui::TestAppContext,
) {
    let hour = Duration::from_secs(3600);
    let time = Time::Executor(cx.executor());
    let (began, at) = (time.cost_now(), time.now());
    cx.executor().advance_clock(hour);
    assert_eq!(time.now() - at, hour, "its time moved on");
    let cost = time.cost_now().saturating_duration_since(began);
    assert!(cost < hour, "not what the test moved it by: {cost:?}");

    let time = Time::stepped(Instant::now());
    let began = time.cost_now();
    time.step(hour);
    assert_eq!(time.cost_now() - began, hour);
}

#[test]
fn a_thread_sleeping_on_a_stepped_time_wakes_once_it_reads_what_it_slept_till() {
    let time = Time::stepped(Instant::now());
    let until = time.now() + Duration::from_millis(30);
    let woke = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let sleeping = std::thread::spawn({
        let (time, woke) = (time.clone(), woke.clone());
        move || {
            time.sleep_until(until);
            woke.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    });
    // Short of what it took, it sleeps on, however long the system's
    // clock goes on meanwhile.
    time.step(Duration::from_millis(20));
    assert!(!woke.load(std::sync::atomic::Ordering::SeqCst));
    time.step(Duration::from_millis(10));
    sleeping.join().unwrap();
    assert!(woke.load(std::sync::atomic::Ordering::SeqCst));
}
