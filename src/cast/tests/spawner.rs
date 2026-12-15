use std::sync::mpsc;

use super::*;

/// Where work was done: its thread's id and name.
fn done_by(spawner: Spawner, name: &str) -> (thread::ThreadId, Option<String>) {
    let (done, doing) = mpsc::channel();
    spawner
        .spawn("work for", name, move || {
            let thread = thread::current();
            done.send((thread.id(), thread.name().map(str::to_owned)))
                .unwrap();
        })
        .unwrap();
    doing.recv().expect("the work done")
}

#[test]
fn here_work_is_done_on_the_callers_thread_before_it_returns() {
    let (done, doing) = mpsc::channel();
    Spawner::Here
        .spawn("work for", "TV", move || {
            done.send(thread::current().id()).unwrap()
        })
        .unwrap();
    assert_eq!(doing.try_recv(), Ok(thread::current().id()), "done already");
}

#[test]
fn on_threads_work_is_done_on_one_of_its_own_named_for_it() {
    let (id, name) = done_by(Spawner::Threads, "TV");
    assert_ne!(id, thread::current().id());
    assert_eq!(name.as_deref(), Some("work for TV"));
    assert_eq!(Spawner::default(), Spawner::Threads, "as the app does it");
}

/// A device's name, which whoever runs it picks, can have a NUL, which a
/// thread's name can't: the work is done all the same.
#[test]
fn work_for_a_device_whose_name_has_a_nul_is_done_on_a_thread_all_the_same() {
    let (id, name) = done_by(Spawner::Threads, "TV\0\u{1}");
    assert_ne!(id, thread::current().id());
    assert_eq!(name.as_deref(), Some("work for TV\u{1}"));
}
