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
    let (hour, minute) = hour_and_minute(at);
    format!("{hour}:{minute:02}")
}

/// Returns the hour and the minute of `at`, in the time zone of this computer.
#[cfg(any(test, not(target_os = "macos")))]
pub fn hour_and_minute(at: SystemTime) -> (u32, u32) {
    let since = at.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let time = libc::time_t::try_from(since).unwrap_or(libc::time_t::MAX);
    // SAFETY: an all-zero tm is a valid one for localtime_r to fill in.
    let mut local: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: both pointers are to values that live through the call.
    let filled = unsafe { libc::localtime_r(&raw const time, &raw mut local) };
    if filled.is_null() {
        return (0, 0);
    }
    let part = |value: libc::c_int| u32::try_from(value).unwrap_or(0);
    (part(local.tm_hour), part(local.tm_min))
}

#[cfg(test)]
#[path = "tests/time.rs"]
mod tests;
