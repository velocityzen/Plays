//! Plays: tests of making a context, run where Vulkan is.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

/// A context with no window, as gpui's offscreen renderers make.
fn context() -> super::super::Context {
    // SAFETY: made and dropped on the test's threads, used by none other.
    unsafe { super::super::Context::init(crate::ContextDesc::default()) }
        .expect("a context, where Vulkan is")
}

/// Freed memory filled from now on, as glibc does with `MALLOC_PERTURB_`
/// set: a look at what was freed under it then leads nowhere, where the
/// freed memory would still look whole.
#[cfg(all(target_os = "linux", target_env = "gnu"))]
fn freed_memory_filled() {
    // From glibc's malloc.h.
    const M_PERTURB: std::ffi::c_int = -6;
    unsafe extern "C" {
        fn mallopt(param: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
    }
    // SAFETY: it only sets what malloc fills memory with from now on.
    let set = unsafe { mallopt(M_PERTURB, 0xa5) };
    assert_eq!(set, 1, "freed memory filled");
}

/// Contexts made and dropped on other threads while one names its objects
/// leave it be: the loader's list of devices isn't changed under the look
/// that names one, as a device is made or destroyed.
#[test]
fn contexts_made_and_dropped_beside_one_naming_its_objects_leave_it_be() {
    const THREADS: usize = 4;
    const EACH: usize = 25;
    // A device destroyed under the look, its memory freed, crashes it.
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    freed_memory_filled();
    let naming = context();
    let semaphore = naming.queue.lock().unwrap().timeline_semaphore;
    let done = AtomicUsize::new(0);
    thread::scope(|scope| {
        for _ in 0..THREADS {
            scope.spawn(|| {
                for _ in 0..EACH {
                    drop(context());
                }
                done.fetch_add(1, Ordering::Relaxed);
            });
        }
        // Named once at least, and on till they're done.
        loop {
            naming.set_object_name(semaphore, "named beside others");
            if done.load(Ordering::Relaxed) == THREADS {
                break;
            }
        }
    });
}
