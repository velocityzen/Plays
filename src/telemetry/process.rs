//! What the process uses of the machine: its memory, CPU time and
//! threads, and on macOS those of the VideoToolbox decoder processes
//! started for it, which decode its video on the GPU.

use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
#[path = "process+linux.rs"]
mod os;
#[cfg(target_os = "macos")]
#[path = "process+macos.rs"]
mod os;

/// What the process used, read at `at`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Usage {
    pub at: Instant,
    /// Its memory, in bytes: on macOS its footprint, as Activity Monitor
    /// counts it; on Linux its resident set.
    pub memory: u64,
    /// The CPU time its threads took so far, all together.
    pub cpu: Duration,
    pub threads: usize,
    /// The decoder processes started for it, on macOS.
    pub decoders: Decoders,
}

/// The decoder processes started for the process: how many run, their
/// footprint and their CPU time so far, all together. None on Linux,
/// which decodes in the process.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Decoders {
    pub count: usize,
    pub memory: u64,
    pub cpu: Duration,
}

/// What the process uses now.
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

/// How many cores the CPU time from `before` to `after` kept busy: 1 for
/// one all the time. None where no time went by between them. CPU time
/// that went down, as a decoder process ends, counts as none.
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
