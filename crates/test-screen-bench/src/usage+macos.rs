//! The resources that a player uses: CPU time, energy of the CPU, memory and
//! wakeups.
//!
//! The numbers come from the kernel. VideoToolbox decodes video in separate
//! processes, so the numbers include the decoder processes that were started
//! for the player.

use std::collections::HashSet;
use std::ffi::{c_int, c_void};
use std::mem::{MaybeUninit, size_of};

use objc2_core_media::CMClock;

use crate::input::now;
use crate::metrics::Usage;

/// What VideoToolbox's decoder processes are named.
const DECODER: &str = "VTDecoderXPCService";

/// `proc_pid_rusage`'s sixth account of a process, `rusage_info_v6`: an
/// id, then counts, these among them.
#[repr(C)]
struct Account {
    uuid: [u8; 16],
    counts: [u64; 56],
}

/// Where each count read is in an account: CPU time in user and system
/// mode, in host time units, and of it the time on performance cores;
/// wakeups from idle and by interrupts; the footprint, in bytes; the CPU's
/// energy, in nanojoules.
const USER_TIME: usize = 0;
const SYSTEM_TIME: usize = 1;
const USER_PERFORMANCE_TIME: usize = 36;
const SYSTEM_PERFORMANCE_TIME: usize = 37;
const IDLE_WAKEUPS: usize = 2;
const INTERRUPT_WAKEUPS: usize = 3;
const FOOTPRINT: usize = 7;
const ENERGY: usize = 40;
/// The account asked for.
const ACCOUNT_V6: c_int = 6;

unsafe extern "C" {
    /// The process macOS holds responsible for `pid`: the app it belongs
    /// to, which for a decoder is the app it decodes for. Not in the SDK's
    /// headers, but in libSystem, as Activity Monitor's grouping has it.
    fn responsibility_get_pid_responsible_for_pid(pid: libc::pid_t) -> libc::pid_t;
}

/// A player whose resources are measured, with its decoder processes.
pub struct Watched {
    pid: i32,
    /// Whom macOS holds responsible for the player: itself, opened as an
    /// app, or what started it, started as a program, as here. Its
    /// decoders are held to the same.
    responsible: i32,
    /// The decoders that ran before it started: another's.
    before: HashSet<i32>,
}

impl Watched {
    /// Creates a measurement of the player with the process id `pid`.
    ///
    /// Call [`decoders`] before the player starts, and pass the result as
    /// `before`. These decoders belong to other programs, and do not count.
    pub fn new(pid: i32, before: HashSet<i32>) -> Self {
        Self {
            pid,
            responsible: responsible_for(pid),
            before,
        }
    }

    /// Returns the resources that the player and its decoders have used since
    /// they started.
    ///
    /// A process that ended does not count.
    pub fn usage(&self) -> Usage {
        let decoders = decoders()
            .into_iter()
            .filter(|&decoder| ours(decoder, responsible_for(decoder), self));
        let pids: Vec<i32> = std::iter::once(self.pid).chain(decoders).collect();
        used_by(&pids, account, now)
    }
}

/// What the processes `pids` have used, as `account` has it, and when by the
/// clock `now`.
///
/// They are listed before the clock is read, as that takes far longer than
/// the accounts do. The time is the middle of reading the accounts, so where
/// the thread is paused meanwhile, no count is further from it than half the
/// pause.
fn used_by(pids: &[i32], account: impl Fn(i32) -> Option<Account>, now: impl Fn() -> f64) -> Usage {
    let start = now();
    let accounts: Vec<Account> = pids.iter().filter_map(|&pid| account(pid)).collect();
    let end = now();
    let mut usage = Usage {
        time: f64::midpoint(start, end),
        processes: accounts.len(),
        ..Usage::default()
    };
    for Account { counts, .. } in &accounts {
        usage.cpu_seconds += seconds(counts[USER_TIME] + counts[SYSTEM_TIME]);
        usage.performance_seconds +=
            seconds(counts[USER_PERFORMANCE_TIME] + counts[SYSTEM_PERFORMANCE_TIME]);
        usage.energy_joules += counts[ENERGY] as f64 / 1e9;
        usage.footprint += counts[FOOTPRINT];
        usage.wakeups += counts[IDLE_WAKEUPS] + counts[INTERRUPT_WAKEUPS];
    }
    usage
}

/// Whether the decoder `pid`, which macOS holds `responsible` responsible
/// for, was started for `watched`: not running before it, and held to it
/// or to whom it's held to.
fn ours(pid: i32, responsible: i32, watched: &Watched) -> bool {
    !watched.before.contains(&pid)
        && responsible > 0
        && (responsible == watched.pid || responsible == watched.responsible)
}

/// Returns the process ids of all running decoder processes of VideoToolbox.
pub fn decoders() -> HashSet<i32> {
    pids()
        .into_iter()
        .filter(|&pid| name_of(pid).as_deref() == Some(DECODER))
        .collect()
}

/// Every process running now.
fn pids() -> Vec<i32> {
    // SAFETY: with no buffer, the call says how many there are.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    let Ok(count) = usize::try_from(count) else {
        return Vec::new();
    };
    // Room for some started meanwhile.
    let mut pids = vec![0; count + 64];
    let Ok(bytes) = c_int::try_from(pids.len() * size_of::<c_int>()) else {
        return Vec::new();
    };
    // SAFETY: the buffer holds `bytes` bytes of ids, written up to there.
    let listed = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast::<c_void>(), bytes) };
    pids.truncate(usize::try_from(listed).unwrap_or(0));
    pids
}

/// The name of the process `pid`, while it runs.
fn name_of(pid: i32) -> Option<String> {
    let mut name = [0u8; 256];
    // SAFETY: the buffer holds as many bytes as it's said to, written up to
    // the length returned.
    let length =
        unsafe { libc::proc_name(pid, name.as_mut_ptr().cast::<c_void>(), name.len() as u32) };
    let length = usize::try_from(length).ok().filter(|&length| length > 0)?;
    Some(String::from_utf8_lossy(&name[..length]).into_owned())
}

/// Whom macOS holds responsible for `pid`; none, as 0 or less, for a
/// process gone.
fn responsible_for(pid: i32) -> i32 {
    // SAFETY: a plain question of the system, of any process id.
    unsafe { responsibility_get_pid_responsible_for_pid(pid) }
}

/// The kernel's account of the process `pid`, while it runs.
fn account(pid: i32) -> Option<Account> {
    let mut account = MaybeUninit::<Account>::zeroed();
    // SAFETY: the account is as big as the sixth flavor's, which is what's
    // written to it.
    let failed = unsafe {
        libc::proc_pid_rusage(
            pid,
            ACCOUNT_V6,
            account.as_mut_ptr().cast::<libc::rusage_info_t>(),
        )
    };
    // SAFETY: zeroed, then filled in where the call succeeded.
    (failed == 0).then(|| unsafe { account.assume_init() })
}

/// Host time units, as CPU time is counted in, in seconds.
fn seconds(units: u64) -> f64 {
    // SAFETY: a plain conversion of a count of the host clock's units.
    unsafe { CMClock::make_host_time_from_system_units(units).seconds() }
}

#[cfg(test)]
#[path = "tests/usage+macos.rs"]
mod tests;
