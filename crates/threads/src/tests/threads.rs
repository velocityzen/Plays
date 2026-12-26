use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, Weak};

use super::*;

/// What threads here work on: the numbers asked for, those done, and
/// whether one works on them.
#[derive(Default)]
struct State {
    runs: Runs,
    asked: Vec<u32>,
    done: Vec<u32>,
}

type Shared = Arc<Mutex<State>>;

/// A gate a thread waits at till it's let through, and says it's at.
struct Gate {
    at: Sender<()>,
    through: Receiver<()>,
}

/// The test's side of a `Gate`.
struct Gated {
    at: Receiver<()>,
    through: Sender<()>,
}

fn gate() -> (Gate, Gated) {
    let ((at, is_at), (lets, through)) = (mpsc::channel(), mpsc::channel());
    let gated = Gated {
        at: is_at,
        through: lets,
    };
    (Gate { at, through }, gated)
}

impl Gate {
    fn wait(&self) {
        self.at.send(()).unwrap();
        self.through.recv().unwrap();
    }
}

#[test]
fn a_panic_says_its_message_or_that_it_gave_none() {
    // What `panic!` gives, with a message and with one formatted, and
    // what `panic_any` can.
    let payloads: [(Box<dyn Any + Send>, &str); 3] = [
        (Box::new("out of frames"), "out of frames"),
        (Box::new(format!("{} frames", 3)), "3 frames"),
        (Box::new(42_u32), "for no reason it gave"),
    ];
    for (payload, said) in payloads {
        assert_eq!(panic_message(&*payload), said);
    }
}

/// By the time a thread says it ended, what its work took with it and
/// what it made are gone, and it's still said to run: after its work
/// panicked, too.
#[test]
fn it_says_it_ended_once_all_its_work_held_is_let_go_of() {
    for panics in [false, true] {
        let shared = Shared::default();
        let (says, said) = mpsc::channel();
        let taken = Arc::new(());
        let held = Arc::downgrade(&taken);
        let work = move || {
            let made = Arc::new(());
            says.send(Arc::downgrade(&made)).unwrap();
            assert!(!panics, "out of frames");
            Arc::strong_count(&taken)
        };
        let (tells, told) = mpsc::channel();
        let after = Arc::clone(&shared);
        let ended = move |ended: Ended<usize>| {
            let made: Weak<()> = said.recv().unwrap();
            let gone = held.upgrade().is_none() && made.upgrade().is_none();
            let mut state = after.lock().unwrap();
            let ran = state.runs.any();
            assert!(state.runs.end(&ended));
            tells.send((gone, ran, ended.how())).unwrap();
        };
        let mut state = shared.lock().unwrap();
        assert!(!state.runs.any(), "none yet");
        let thread = state.runs.start("works".into(), work, ended).unwrap();
        assert!(state.runs.any(), "from its start on");
        drop(state);
        thread.join().unwrap();
        let how = if panics {
            Err("out of frames".to_owned())
        } else {
            Ok(1)
        };
        assert_eq!(told.recv().unwrap(), (true, true, how));
        assert!(!shared.lock().unwrap().runs.any());
    }
}

/// A thread whose end comes only once another was started in its place
/// ends nothing of that one's.
#[test]
fn a_late_end_leaves_the_state_to_the_thread_started_since() {
    let shared = Shared::default();
    let start = |gate: Gate| {
        let after = Arc::clone(&shared);
        let ended = move |ended: Ended<()>| {
            gate.wait();
            after.lock().unwrap().runs.end(&ended);
        };
        let runs = &mut shared.lock().unwrap().runs;
        runs.start("works".into(), || (), ended).unwrap()
    };
    let ((first, let_first), (second, let_second)) = (gate(), gate());
    let one = start(first);
    let_first.at.recv().unwrap();
    let other = start(second);
    let_first.through.send(()).unwrap();
    one.join().unwrap();
    assert!(shared.lock().unwrap().runs.any(), "the other's still on");
    let_second.at.recv().unwrap();
    let_second.through.send(()).unwrap();
    other.join().unwrap();
    assert!(!shared.lock().unwrap().runs.any());
}

/// Do what's asked for on a thread, till nothing is, which waits at
/// `gate` between its last look and its end.
fn do_asked(shared: &Shared, state: &mut State, gate: &Arc<Mutex<Gate>>) {
    let (doing, after) = (Arc::clone(shared), Arc::clone(shared));
    let work = move || {
        let mut state = doing.lock().unwrap();
        let asked = std::mem::take(&mut state.asked);
        state.done.extend(asked);
    };
    let gate = Arc::clone(gate);
    let ended = move |ended: Ended<()>| {
        gate.lock().unwrap().wait();
        let mut state = after.lock().unwrap();
        if state.runs.end(&ended) && !state.asked.is_empty() {
            do_asked(&after, &mut state, &gate);
        }
    };
    state.runs.start("does".into(), work, ended).unwrap();
}

/// What's asked for once a thread took its last look, but before it said
/// it ended, is found as it says so.
#[test]
fn whats_asked_for_as_a_thread_ends_is_done() {
    let shared = Shared::default();
    let (gate, gated) = gate();
    let gate = Arc::new(Mutex::new(gate));
    let mut state = shared.lock().unwrap();
    state.asked.push(1);
    do_asked(&shared, &mut state, &gate);
    drop(state);
    gated.at.recv().unwrap();
    {
        let mut state = shared.lock().unwrap();
        assert_eq!(state.done, [1]);
        // One runs, as far as is said, so none is started for it.
        assert!(state.runs.any());
        state.asked.push(2);
    }
    gated.through.send(()).unwrap();
    // The one started for it ends too.
    gated.at.recv().unwrap();
    assert_eq!(shared.lock().unwrap().done, [1, 2]);
    gated.through.send(()).unwrap();
}

/// Started for a state that says itself how far its thread is, one tells
/// it its end the same way, once all its work held is let go of.
#[test]
fn a_thread_a_state_speaks_for_itself_tells_it_its_end() {
    for panics in [false, true] {
        let taken = Arc::new(());
        let held = Arc::downgrade(&taken);
        let work = move || {
            assert!(!panics, "out of frames");
            Arc::strong_count(&taken)
        };
        let (tells, told) = mpsc::channel();
        let ended = move |ended: Ended<usize>| {
            let name = thread::current().name().map(str::to_owned);
            tells
                .send((held.upgrade().is_none(), name, ended.how()))
                .unwrap();
        };
        start("works".into(), work, ended).unwrap().join().unwrap();
        let how = if panics {
            Err("out of frames".to_owned())
        } else {
            Ok(1)
        };
        assert_eq!(told.recv().unwrap(), (true, Some("works".into()), how));
    }
}
