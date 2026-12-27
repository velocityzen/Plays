use std::io::Write;
use std::os::unix::process::ExitStatusExt;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use crate::testing::{
    Ending, Gate, HoldingBack, Work, changed, changes, changes_here, holds_back, until,
};

/// The changes a thread says count for it, and those of another thread,
/// as a test running beside it, don't, though they count in all.
#[test]
fn a_thread_counts_the_changes_it_says_and_no_others() {
    let (here, all) = (changes_here(), changes());
    thread::spawn(changed).join().unwrap();
    assert_eq!(changes_here(), here, "another thread's");
    assert!(changes() > all);
    changed();
    assert_eq!(changes_here(), here + 1);
}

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

/// Work goes on till it's done, but a gate a test holds a thread doing it
/// at settles it till the gate opens: its own thread, or one it started
/// for its part of it. A gate that stands for the work, and one already
/// open, hold none of it.
#[test]
fn work_is_settled_once_done_or_while_a_test_holds_a_thread_of_it_at_a_gate() {
    let work = Work::started();
    assert!(!work.settled(), "at work");
    let held = Arc::new(Gate::default());
    let working = Arc::new(Gate::working());
    let doing = thread::spawn({
        let (work, held, working) = (work.clone(), held.clone(), working.clone());
        move || {
            work.set_current();
            let carried = Work::current();
            let part = thread::spawn(move || {
                carried
                    .expect("the work of the thread that started it")
                    .set_current();
                held.pass();
            });
            part.join().unwrap();
            working.pass();
        }
    });
    held.wait_reached(1);
    assert!(work.settled(), "held at a gate");
    held.open();
    assert!(!work.settled(), "at work again as the gate opens");
    working.wait_reached(1);
    assert!(!work.settled(), "at a gate that stands for the work");
    working.open();
    doing.join().unwrap();
    assert!(!work.settled(), "not done yet");

    let open = Gate::default();
    open.open();
    work.set_current();
    open.pass();
    assert!(!work.settled(), "a gate already open holds none of it");
    work.done();
    assert!(work.settled(), "done");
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

#[test]
fn a_wait_for_a_child_process_ends_as_it_ends_after_the_last_change() {
    let mut cat = Command::new("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = cat.stdin.take();
    input.as_mut().unwrap().write_all(b"said").unwrap();
    let ending = Ending::of(cat);
    let mut output = None;
    let mut looks = 0;
    until(|| {
        looks += 1;
        output = ending.output();
        // It ends once its input closes: after the first look, nothing
        // else changing.
        input.take();
        output.is_some()
    });
    let Output { status, stdout, .. } = output.unwrap();
    assert!(status.success(), "{status}");
    assert_eq!(stdout, b"said");
    assert!(looks > 1, "it couldn't end before the first look");
    assert!(ending.output().is_none(), "given once");
}

#[test]
fn a_wait_for_a_child_process_killed_ends_with_its_signal() {
    let mut cat = Command::new("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    cat.kill().unwrap();
    let ending = Ending::of(cat);
    let mut output = None;
    until(|| {
        output = ending.output();
        output.is_some()
    });
    let Output { status, stdout, .. } = output.unwrap();
    assert_eq!(status.signal(), Some(libc::SIGKILL), "{status}");
    assert!(stdout.is_empty());
}
