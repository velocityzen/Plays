use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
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
    if let Some(gone) = calls.gone.lock().take() {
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
