//! Times, in seconds: shown as a clock shows them, and read as the
//! command line and Go to… take them typed, in seconds, or minutes and
//! seconds, or hours, minutes and seconds; and times of day.

use std::fmt;
use std::str::FromStr;
use std::time::{SystemTime, UNIX_EPOCH};

/// A time, or how long something lasts, in seconds. One read from outside
/// the app is a number (`finite`).
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd, serde::Deserialize)]
#[serde(try_from = "f64")]
pub struct Seconds(pub f64);

/// A time in the parts a clock shows: its fraction of a second in as many
/// places as it was asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    pub hours: u64,
    pub minutes: u64,
    pub seconds: u64,
    pub fraction: u64,
}

impl Seconds {
    /// `seconds`, unless it's NaN or infinite.
    pub fn finite(seconds: f64) -> Option<Self> {
        seconds.is_finite().then_some(Self(seconds))
    }

    /// As a clock shows it to `places` places of a second, rounded to
    /// them, or with none cut to whole seconds, as a clock ticks. Before 0,
    /// and what isn't a time, is 0.
    pub fn clock(self, places: usize) -> Clock {
        let scale = 10_u64.pow(places.min(9) as u32);
        let scaled = self.0.max(0.0) * scale as f64;
        let units = if places == 0 {
            scaled.floor()
        } else {
            scaled.round()
        } as u64;
        let (whole, fraction) = (units / scale, units % scale);
        Clock {
            hours: whole / 3600,
            minutes: whole / 60 % 60,
            seconds: whole % 60,
            fraction,
        }
    }
}

/// As a clock shows it, its hours once there are any: `1:02:05`, or `0:59`
/// under an hour, cut to whole seconds; to a precision, rounded to that
/// many places, `0:12.3`; and with `#`, its hours always, `0:01:30.500`.
impl fmt::Display for Seconds {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let places = f.precision().unwrap_or(0).min(9);
        let Clock {
            hours,
            minutes,
            seconds,
            fraction,
        } = self.clock(places);
        if hours > 0 || f.alternate() {
            write!(f, "{hours}:{minutes:02}:{seconds:02}")?;
        } else {
            write!(f, "{minutes}:{seconds:02}")?;
        }
        if places > 0 {
            write!(f, ".{fraction:0places$}")?;
        }
        Ok(())
    }
}

/// The time of day `at` is where Plays runs, as a clock shows it: on
/// macOS as its region has it, `10:45 PM` or `22:45`; else on a 24-hour
/// clock.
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

/// The time of day `at` is where Plays runs, as a clock shows it: on
/// macOS as its region has it, `10:45 PM` or `22:45`; else on a 24-hour
/// clock.
#[cfg(not(target_os = "macos"))]
pub fn of_day(at: SystemTime) -> String {
    let (hour, minute) = hour_and_minute(at);
    format!("{hour}:{minute:02}")
}

/// The hour and minute `at` is where Plays runs.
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

/// What isn't a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotATime;

impl fmt::Display for NotATime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a time, as 90, 90.5, 1:30 or 1:02:03.5")
    }
}

/// What `finite` takes.
impl TryFrom<f64> for Seconds {
    type Error = NotATime;

    fn try_from(seconds: f64) -> Result<Self, NotATime> {
        Self::finite(seconds).ok_or(NotATime)
    }
}

/// As `read` reads it.
impl FromStr for Seconds {
    type Err = NotATime;

    fn from_str(given: &str) -> Result<Self, NotATime> {
        read(given).map(Self).ok_or(NotATime)
    }
}

/// The seconds `given` says: 90 or 90.5; minutes and seconds, 1:30; or
/// hours, minutes and seconds, 1:02:03.5. Only seconds have a fraction,
/// and after the first, each is under 60. None if its minutes are more
/// than a `u64` counts.
fn read(given: &str) -> Option<f64> {
    let parts: Vec<&str> = given.split(':').collect();
    let (last, before) = parts.split_last()?;
    if before.len() > 2 {
        return None;
    }
    let (seconds, fraction) = last.split_once('.').unwrap_or((last, "0"));
    whole(seconds)?;
    whole(fraction)?;
    let seconds: f64 = last.parse().ok()?;
    if !before.is_empty() && seconds >= 60.0 {
        return None;
    }
    let mut minutes: u64 = 0;
    for (index, part) in before.iter().enumerate() {
        let part = whole(part)?;
        if index > 0 && part >= 60 {
            return None;
        }
        minutes = minutes.checked_mul(60)?.checked_add(part)?;
    }
    Some(minutes as f64 * 60.0 + seconds)
}

/// The whole number `digits` says, if it's only digits: no sign, no
/// spaces.
pub fn whole(digits: &str) -> Option<u64> {
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

#[cfg(test)]
#[path = "tests/time.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/time_properties.rs"]
mod properties;
