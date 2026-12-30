//! The memory pressure of Linux, from PSI triggers on `/proc/pressure/memory`.
//!
//! PSI (pressure stall information) reports how long tasks waited for memory.
//! Not every kernel has it.

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::fd::AsRawFd;
use std::sync::Arc;

use super::of_stalls;
use crate::frame_cache::Files;

/// Tasks stalled on memory this long in a window this long, in
/// microseconds: a window of 2 seconds, as one without privileges must be
/// a multiple of.
const STALLS: &str = "300000 2000000";
/// How long with no stalls, in milliseconds, before the pressure's over.
const CALM: i32 = 10_000;

/// Follow it on a thread of its own, for as long as the app runs, telling
/// `files`.
pub(super) fn watch(files: Arc<Files>) {
    let (Some(some), Some(all)) = (trigger("some"), trigger("full")) else {
        log::warn!("no memory pressure to follow");
        return;
    };
    let spawned = std::thread::Builder::new()
        .name("memory pressure".into())
        .spawn(move || follow(&some, &all, &files));
    if let Err(err) = spawned {
        log::warn!("could not follow memory pressure: {err}");
    }
}

/// A trigger for `which` tasks stalling: `some` or `full`, all of them.
fn trigger(which: &str) -> Option<File> {
    let mut file = (OpenOptions::new().read(true).write(true))
        .open("/proc/pressure/memory")
        .ok()?;
    file.write_all(format!("{which} {STALLS}\0").as_bytes())
        .ok()?;
    Some(file)
}

/// Tell `files` each stall, and the calm after the last.
fn follow(some: &File, all: &File, files: &Files) {
    let mut pressed = false;
    loop {
        let mut fds = [some, all].map(|file| libc::pollfd {
            fd: file.as_raw_fd(),
            events: libc::POLLPRI,
            revents: 0,
        });
        // SAFETY: the descriptors of two files open as long as this runs.
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), 2, CALM) };
        if ready < 0 {
            if std::io::Error::last_os_error().kind() == ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        if fds.iter().any(|fd| fd.revents & libc::POLLERR != 0) {
            return;
        }
        if ready == 0 && !pressed {
            continue;
        }
        pressed = ready > 0;
        let [some, all] = fds.map(|fd| fd.revents & libc::POLLPRI != 0);
        files.set_pressure(of_stalls(some, all));
    }
}
