use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use core_graphics::display::CGDisplay;
use parking_lot::Mutex;

use super::*;
use crate::dispatch_sys::dispatch_get_global_queue;

/// What a display link on a queue of its own is given: how often it's
/// called, and who's told once it's let go of.
struct Calls {
    count: AtomicUsize,
    gone: Mutex<Option<mpsc::Sender<()>>>,
}

unsafe extern "C" fn called(data: *mut c_void) {
    let calls = unsafe { &*(data as *const Calls) };
    calls.count.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn let_go(data: *mut c_void) {
    let calls = unsafe { Arc::from_raw(data as *const Calls) };
    let gone = calls.gone.lock().take();
    // Let go of before it's told, so it finds the display link's share
    // gone.
    drop(calls);
    if let Some(gone) = gone {
        gone.send(()).ok();
    }
}

/// A display link calling on a queue of its own, as the main display
/// refreshes; how often it's called, and word once it's let go of.
fn on_a_queue() -> (DisplayLink, Arc<Calls>, mpsc::Receiver<()>) {
    let (gone, went) = mpsc::channel();
    let calls = Arc::new(Calls {
        count: AtomicUsize::new(0),
        gone: Mutex::new(Some(gone)),
    });
    let data = Arc::into_raw(calls.clone()) as *mut c_void;
    let link = unsafe {
        DisplayLink::on_queue(
            CGDisplay::main().id,
            data,
            called,
            dispatch_get_global_queue(0, 0),
            Some(let_go),
            None,
        )
    }
    .unwrap();
    (link, calls, went)
}

#[test]
fn a_display_link_on_a_queue_calls_as_the_screen_refreshes_and_lets_go_once_dropped() {
    let (mut link, calls, went) = on_a_queue();
    link.start().unwrap();
    link.start().unwrap();
    let given_up = Instant::now() + Duration::from_secs(2);
    while calls.count.load(Ordering::Relaxed) < 3 {
        assert!(
            Instant::now() < given_up,
            "not called as the screen refreshes"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    link.stop().unwrap();
    link.stop().unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let stopped = calls.count.load(Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        calls.count.load(Ordering::Relaxed),
        stopped,
        "stopped, not called"
    );
    drop(link);
    went.recv_timeout(Duration::from_secs(1))
        .expect("let go of once dropped");
    assert_eq!(Arc::strong_count(&calls), 1);
}

#[test]
fn a_display_link_never_started_or_dropped_running_lets_go() {
    let (link, calls, went) = on_a_queue();
    drop(link);
    went.recv_timeout(Duration::from_secs(1))
        .expect("let go of, never started");
    assert_eq!(calls.count.load(Ordering::Relaxed), 0);

    let (mut link, _, went) = on_a_queue();
    link.start().unwrap();
    drop(link);
    went.recv_timeout(Duration::from_secs(1))
        .expect("let go of, dropped running");
}

#[test]
fn a_refresh_shows_as_far_off_as_its_host_time_and_none_gone_by_or_too_far_off() {
    let (now, frequency) = unsafe { (sys::CVGetCurrentHostTime(), sys::CVGetHostClockFrequency()) };
    let ahead = |seconds: f64| now + (seconds * frequency) as u64;
    let before = Instant::now();
    let shows = instant_of(ahead(0.016)).expect("a refresh ahead");
    let after = Instant::now();
    assert!(
        shows >= before + Duration::from_millis(15) && shows <= after + Duration::from_millis(17),
        "{:?} after asking",
        shows - before
    );
    let gone_by = now - (0.01 * frequency) as u64;
    assert_eq!(instant_of(gone_by), None, "a refresh asked for late");
    assert_eq!(instant_of(0), None, "none said");
    assert_eq!(instant_of(ahead(1.0)), None, "too far off for a refresh");
}

/// What a display link noting when each refresh shows is given: where it
/// notes it, how often it's called, and how many of those calls came
/// before the refresh they're for showed.
struct Noted {
    shows: Arc<AtomicU64>,
    calls: AtomicUsize,
    ahead: AtomicUsize,
}

unsafe extern "C" fn called_noted(data: *mut c_void) {
    let noted = unsafe { &*(data as *const Noted) };
    if instant_of(noted.shows.load(Ordering::Relaxed)).is_some() {
        noted.ahead.fetch_add(1, Ordering::Relaxed);
    }
    noted.calls.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn let_go_of_noted(data: *mut c_void) {
    drop(unsafe { Arc::from_raw(data as *const Noted) });
}

#[test]
fn a_display_link_on_a_queue_notes_when_the_refresh_its_called_for_shows() {
    let shows = Arc::new(AtomicU64::new(0));
    let noted = Arc::new(Noted {
        shows: shows.clone(),
        calls: AtomicUsize::new(0),
        ahead: AtomicUsize::new(0),
    });
    let data = Arc::into_raw(noted.clone()) as *mut c_void;
    let mut link = unsafe {
        DisplayLink::on_queue(
            CGDisplay::main().id,
            data,
            called_noted,
            dispatch_get_global_queue(0, 0),
            Some(let_go_of_noted),
            Some(shows),
        )
    }
    .unwrap();
    link.start().unwrap();
    let given_up = Instant::now() + Duration::from_secs(2);
    while noted.calls.load(Ordering::Relaxed) < 10 {
        assert!(
            Instant::now() < given_up,
            "not called as the screen refreshes"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    drop(link);
    let (calls, ahead) = (
        noted.calls.load(Ordering::Relaxed),
        noted.ahead.load(Ordering::Relaxed),
    );
    assert!(
        ahead * 2 > calls,
        "{ahead} of {calls} called before the refresh they're for showed"
    );
}
