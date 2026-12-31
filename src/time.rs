//! Times of day, and functions of `media::time` for times in seconds.

use std::time::{SystemTime, UNIX_EPOCH};

pub use media::time::{Clock, Seconds, parse_whole_number};

/// Returns the time of day as text for the user, in the time zone of this
/// computer.
///
/// On macOS, the format comes from the region of the user, such as `10:45 PM`
/// or `22:45`. On other systems, it has 24 hours.
#[cfg(target_os = "macos")]
pub fn of_day(at: SystemTime) -> String {
    use objc2_foundation::{NSDate, NSDateFormatter, NSDateFormatterStyle};

    let since = at
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    let formatter = NSDateFormatter::new();
    formatter.setDateStyle(NSDateFormatterStyle::NoStyle);
    formatter.setTimeStyle(NSDateFormatterStyle::ShortStyle);
    let date = NSDate::dateWithTimeIntervalSince1970(since);
    formatter.stringFromDate(&date).to_string()
}

/// Returns the time of day as text for the user, in the time zone of this
/// computer.
///
/// On macOS, the format comes from the region of the user, such as `10:45 PM`
/// or `22:45`. On other systems, it has 24 hours.
#[cfg(not(target_os = "macos"))]
pub fn of_day(at: SystemTime) -> String {
    let Clock { hours, minutes, .. } = clock_of_day(at);
    format!("{hours}:{minutes:02}")
}

/// Returns the time of day of `at` in whole seconds, in the time zone of this
/// computer.
pub fn clock_of_day(at: SystemTime) -> Clock {
    let since = at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let time = libc::time_t::try_from(since).unwrap_or(libc::time_t::MAX);
    // SAFETY: an all-zero tm is a valid one for localtime_r to fill in.
    let mut local: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are to values that live through the call.
    let filled = unsafe { libc::localtime_r(&raw const time, &raw mut local) };
    let part = |value: libc::c_int| match filled.is_null() {
        true => 0,
        false => u64::try_from(value).unwrap_or(0),
    };
    Clock {
        hours: part(local.tm_hour),
        minutes: part(local.tm_min),
        seconds: part(local.tm_sec),
        fraction: 0,
    }
}

#[cfg(test)]
#[path = "tests/time.rs"]
mod tests;
