//! The resources that the process uses on Linux, from `/proc`.
//!
//! Linux decodes video in the process itself, so there are no decoder
//! processes.

use super::Decoders;

/// The process's resident set and threads.
pub(super) fn read() -> (u64, usize, Decoders) {
    let memory = std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|statm| resident_pages(&statm))
        .map_or(0, |pages| pages.saturating_mul(page_size()));
    let threads = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| threads(&status))
        .unwrap_or(0);
    (memory, threads, Decoders::default())
}

/// The pages resident, as `/proc/self/statm` has them second.
pub(super) fn resident_pages(statm: &str) -> Option<u64> {
    statm.split_whitespace().nth(1)?.parse().ok()
}

/// The threads, as `/proc/self/status` has them on its `Threads:` line.
pub(super) fn threads(status: &str) -> Option<usize> {
    status
        .lines()
        .find_map(|line| line.strip_prefix("Threads:"))?
        .trim()
        .parse()
        .ok()
}

fn page_size() -> u64 {
    // SAFETY: a plain question of the system.
    let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
    u64::try_from(size).unwrap_or(4096)
}
