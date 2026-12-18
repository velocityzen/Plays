mod changes;
mod sources;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::TestAppContext;

use crate::testing::{Gate, wait_until};

/// A task that another thread wakes, as a socket's thread does, is run by
/// a test waiting for what it does: the wait looks again once it's queued.
#[gpui::test]
fn a_wait_runs_a_task_that_another_thread_wakes(cx: &mut TestAppContext) {
    let (send, heard) = futures::channel::oneshot::channel::<()>();
    let done = Rc::new(Cell::new(false));
    cx.spawn({
        let done = done.clone();
        async move |_| {
            heard.await.ok();
            done.set(true);
        }
    })
    .detach();
    let gate = Arc::new(Gate::default());
    let sending = std::thread::spawn({
        let gate = gate.clone();
        move || {
            gate.pass();
            send.send(()).ok();
        }
    });
    // Its change, as it comes to the gate, made before the wait.
    gate.wait_reached(1);
    wait_until(cx, |_| {
        // Sent only once the test waits, which nothing else then wakes.
        gate.open();
        done.get()
    });
    sending.join().unwrap();
}
