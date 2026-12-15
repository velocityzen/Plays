use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use crate::testing::{Gate, HoldingBack, changed, holds_back, until};

#[test]
fn a_test_waiting_for_a_state_is_woken_as_another_thread_changes_it() {
    let done = Arc::new(AtomicBool::new(false));
    let looked = Arc::new(AtomicBool::new(false));
    let changing = thread::spawn({
        let (done, looked) = (done.clone(), looked.clone());
        move || {
            // A change that leaves it waiting, then the one it waits for.
            until(|| looked.load(Ordering::SeqCst));
            changed();
            done.store(true, Ordering::SeqCst);
            changed();
        }
    });
    let mut looks = 0;
    until(|| {
        looks += 1;
        // Read before it's told this looked, so the first look can't see
        // it done.
        let now = done.load(Ordering::SeqCst);
        looked.store(true, Ordering::SeqCst);
        changed();
        now
    });
    assert!(done.load(Ordering::SeqCst) && looks > 1);
    changing.join().unwrap();
}

#[test]
fn a_state_reached_before_the_wait_ends_it_at_once() {
    until(|| true);
}

#[test]
fn a_thread_at_a_gate_held_goes_on_once_its_opened_and_one_after_at_once() {
    let gate = Arc::new(Gate::default());
    let passed = Arc::new(AtomicBool::new(false));
    let passing = thread::spawn({
        let (gate, passed) = (gate.clone(), passed.clone());
        move || {
            gate.pass();
            passed.store(true, Ordering::SeqCst);
            changed();
        }
    });
    gate.wait_reached(1);
    assert!(!passed.load(Ordering::SeqCst), "held at the gate");
    gate.open();
    until(|| passed.load(Ordering::SeqCst));
    passing.join().unwrap();
    gate.pass();
    assert_eq!(gate.reached(), 2);
}

#[test]
fn a_stream_is_held_back_while_its_own_server_holds_it_and_no_longer() {
    // Ports nothing listens on, as no other test's server has them.
    let stream = "http://127.0.0.1:1/stream.ts";
    assert!(!holds_back(stream));
    let holding = HoldingBack::new("127.0.0.1:1".into());
    assert!(holds_back(stream));
    // Not a stream from another server, nor one whose port starts alike.
    assert!(!holds_back("http://127.0.0.1:2/stream.ts"));
    assert!(!holds_back("http://127.0.0.1:10/stream.ts"));
    drop(holding);
    assert!(!holds_back(stream));
}
