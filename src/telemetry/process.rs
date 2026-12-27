//! The resources that the process uses: memory, CPU time and threads.
//!
//! On macOS, VideoToolbox decodes video in separate processes. Their use is
//! counted separately, as [`Decoders`].

use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
#[path = "process+linux.rs"]
mod os;
#[cfg(target_os = "macos")]
#[path = "process+macos.rs"]
mod os;

/// The resources that the process used until the time `at`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Usage {
    pub at: Instant,
    /// The memory of the process, in bytes.
    ///
    /// On macOS, this is the footprint, which Activity Monitor shows. On
    /// Linux, it is the resident set, which is the part of the memory that is
    /// in RAM.
    pub memory: u64,
    /// The CPU time that all threads used since the process started.
    pub cpu: Duration,
    pub threads: usize,
    /// The decoder processes of VideoToolbox. All values are zero on Linux.
    pub decoders: Decoders,
}

/// The decoder processes that VideoToolbox runs for Plays: their number, and
/// their memory and CPU time together.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Decoders {
    pub count: usize,
    pub memory: u64,
    pub cpu: Duration,
}

/// Returns the resources that the process uses now.
pub fn now() -> Usage {
    let at = Instant::now();
    let (memory, threads, decoders) = os::read();
    Usage {
        at,
        memory,
        cpu: cpu_time(),
        threads,
        decoders,
    }
}

/// Returns the average number of CPU cores that were busy between two readings
/// of the CPU time.
///
/// The value 1 means that one core was busy all the time. Returns `None` if no
/// time passed. If the CPU time went down, because a decoder process ended, it
/// returns 0.
pub fn cores(before: (Instant, Duration), after: (Instant, Duration)) -> Option<f64> {
    let wall = after.0.checked_duration_since(before.0)?;
    if wall.is_zero() {
        return None;
    }
    Some(after.1.saturating_sub(before.1).as_secs_f64() / wall.as_secs_f64())
}

/// The CPU time the process took so far, its threads' all together.
fn cpu_time() -> Duration {
    // SAFETY: zeroed is a valid `rusage`, filled in by the call.
    let usage = unsafe {
        let mut usage = std::mem::zeroed::<libc::rusage>();
        libc::getrusage(libc::RUSAGE_SELF, &raw mut usage);
        usage
    };
    let time = |time: libc::timeval| {
        Duration::from_secs(time.tv_sec.unsigned_abs())
            + Duration::from_micros(u64::try_from(time.tv_usec).unwrap_or(0))
    };
    time(usage.ru_utime) + time(usage.ru_stime)
}

#[cfg(test)]
#[path = "tests/process.rs"]
mod tests;
