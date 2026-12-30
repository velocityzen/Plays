//! The memory pressure of macOS, from a dispatch source.

use std::ffi::c_void;
use std::sync::Arc;

use super::of_dispatch;
use crate::frame_cache::Files;

/// The pressures the source tells of: normal, a warning and critical.
const LEVELS: usize = 1 | 2 | 4;

unsafe extern "C" {
    static _dispatch_source_type_memorypressure: c_void;
    fn dispatch_get_global_queue(identifier: isize, flags: usize) -> *mut c_void;
    fn dispatch_source_create(
        kind: *const c_void,
        handle: usize,
        mask: usize,
        queue: *mut c_void,
    ) -> *mut c_void;
    fn dispatch_set_context(object: *mut c_void, context: *mut c_void);
    fn dispatch_source_set_event_handler_f(
        source: *mut c_void,
        handler: extern "C" fn(*mut c_void),
    );
    fn dispatch_source_get_data(source: *mut c_void) -> usize;
    fn dispatch_resume(object: *mut c_void);
}

/// What the handler of a source is given.
struct Following {
    source: *mut c_void,
    files: Arc<Files>,
}

/// Follow it on a dispatch queue of the system's, for as long as the app
/// runs, telling `files`.
pub(super) fn watch(files: Arc<Files>) {
    // SAFETY: a memory-pressure source on a global queue, never released,
    // nor is the context its handler is given.
    unsafe {
        let queue = dispatch_get_global_queue(0, 0);
        let kind = &raw const _dispatch_source_type_memorypressure;
        let source = dispatch_source_create(kind, 0, LEVELS, queue);
        if source.is_null() {
            log::warn!("no memory pressure to follow");
            return;
        }
        let context = Box::new(Following { source, files });
        dispatch_set_context(source, Box::into_raw(context).cast());
        dispatch_source_set_event_handler_f(source, pressed);
        dispatch_resume(source);
    }
}

/// The source says the pressure changed.
extern "C" fn pressed(context: *mut c_void) {
    // SAFETY: the context set on the source of this handler, never freed.
    let context = unsafe { &*context.cast::<Following>() };
    // SAFETY: the source this handler was set on.
    let data = unsafe { dispatch_source_get_data(context.source) };
    context.files.set_pressure(of_dispatch(data));
}
