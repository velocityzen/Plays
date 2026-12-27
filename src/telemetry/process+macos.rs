//! The resources that the process uses on macOS, from the kernel.
//!
//! They include the decoder processes that VideoToolbox, the video decoder of
//! macOS, runs for Plays.

use std::ffi::{c_int, c_void};
use std::mem::{MaybeUninit, size_of};
use std::time::Duration;

use objc2_core_media::CMClock;

use super::Decoders;

/// What VideoToolbox's decoder processes are named.
const DECODER: &str = "VTDecoderXPCService";

unsafe extern "C" {
    /// The process macOS holds responsible for `pid`: the app it belongs
    /// to, which for a decoder is the app it decodes for. Not in the SDK's
    /// headers, but in libSystem, as Activity Monitor's grouping has it.
    fn responsibility_get_pid_responsible_for_pid(pid: libc::pid_t) -> libc::pid_t;
}

/// The process's footprint and threads, and its decoder processes.
pub(super) fn read() -> (u64, usize, Decoders) {
    let pid = std::process::id() as i32;
    let memory = account(pid).map_or(0, |account| account.ri_phys_footprint);
    (memory, threads(pid), decoders(pid))
}

/// The decoder processes held to `pid`, or to whom it's held to: the app
/// itself, or, started as a program, what started it.
fn decoders(pid: i32) -> Decoders {
    let ours = [pid, responsible_for(pid)];
    let mut decoders = Decoders::default();
    for decoder in pids() {
        if name_of(decoder).as_deref() != Some(DECODER) {
            continue;
        }
        let responsible = responsible_for(decoder);
        if responsible <= 0 || !ours.contains(&responsible) {
            continue;
        }
        if let Some(account) = account(decoder) {
            decoders.count += 1;
            decoders.memory += account.ri_phys_footprint;
            decoders.cpu += host_time(account.ri_user_time + account.ri_system_time);
        }
    }
    decoders
}

/// How many threads `pid` has; 0 for a process gone.
fn threads(pid: i32) -> usize {
    let mut info = MaybeUninit::<libc::proc_taskinfo>::zeroed();
    let size = size_of::<libc::proc_taskinfo>() as c_int;
    // SAFETY: the buffer holds a task's info, which is what's written to
    // it, `size` bytes when the call succeeds.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTASKINFO,
            0,
            info.as_mut_ptr().cast::<c_void>(),
            size,
        )
    };
    if written != size {
        return 0;
    }
    // SAFETY: zeroed, then filled in whole.
    let info = unsafe { info.assume_init() };
    usize::try_from(info.pti_threadnum).unwrap_or(0)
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
fn account(pid: i32) -> Option<libc::rusage_info_v4> {
    let mut account = MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // SAFETY: the account is as big as the fourth flavor's, which is
    // what's written to it.
    let failed = unsafe {
        libc::proc_pid_rusage(
            pid,
            libc::RUSAGE_INFO_V4,
            account.as_mut_ptr().cast::<libc::rusage_info_t>(),
        )
    };
    // SAFETY: zeroed, then filled in where the call succeeded.
    (failed == 0).then(|| unsafe { account.assume_init() })
}

/// `units` of the host's clock, which the kernel counts CPU time in.
fn host_time(units: u64) -> Duration {
    // SAFETY: a plain conversion of a count of the host clock's units.
    let seconds = unsafe { CMClock::make_host_time_from_system_units(units).seconds() };
    Duration::try_from_secs_f64(seconds).unwrap_or_default()
}
