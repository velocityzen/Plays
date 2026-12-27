//! Times in seconds, written and read in the form of a clock.
//!
//! [`Seconds`] prints a time such as `1:02:05`. It also reads a time that a
//! user typed: seconds (`90.5`), minutes and seconds (`1:30`), or hours,
//! minutes and seconds (`1:02:03.5`).

use std::fmt;
use std::str::FromStr;

/// A time or a length in seconds.
///
/// A value that is parsed or deserialized is never NaN or infinite.
///
/// The [`Display`](fmt::Display) output shows hours only if there are any, as
/// in `1:02:05` and `0:59`, and cuts the value to whole seconds. With a
/// precision, as in `{:.1}`, it rounds to that number of decimals. With `#`,
/// it always shows the hours.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd, serde::Deserialize)]
#[serde(try_from = "f64")]
pub struct Seconds(pub f64);

/// A time in the parts that a clock shows. [`Seconds::clock`] creates it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Clock {
    /// The full hours.
    pub hours: u64,
    /// The minutes, from 0 to 59.
    pub minutes: u64,
    /// The seconds, from 0 to 59.
    pub seconds: u64,
    /// The decimals of the seconds as a whole number. For example, 5 means
    /// 0.05 seconds if the clock has two decimals.
    pub fraction: u64,
}

impl Seconds {
    /// Creates a time, or returns `None` if `seconds` is NaN or infinite.
    pub fn finite(seconds: f64) -> Option<Self> {
        seconds.is_finite().then_some(Self(seconds))
    }

    /// Splits the time into the parts of a clock with this number of decimals,
    /// at most 9.
    ///
    /// With no decimals, the time is cut to whole seconds, as on a clock.
    /// Otherwise it is rounded. A negative time and NaN become 0.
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

/// Writes the time as a clock shows it, such as `1:02:05`. See [`Seconds`] for
/// the options.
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

/// The error for a text or a number that is not a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotATime;

impl fmt::Display for NotATime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a time, as 90, 90.5, 1:30 or 1:02:03.5")
    }
}

/// Accepts each number that is not NaN or infinite.
impl TryFrom<f64> for Seconds {
    type Error = NotATime;

    fn try_from(seconds: f64) -> Result<Self, NotATime> {
        Self::finite(seconds).ok_or(NotATime)
    }
}

/// Reads seconds (`90.5`), minutes and seconds (`1:30`), or hours, minutes and
/// seconds (`1:02:03.5`).
///
/// Only the seconds can have decimals. Each part after the first is less than
/// 60.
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
    parse_whole_number(seconds)?;
    parse_whole_number(fraction)?;
    let seconds: f64 = last.parse().ok()?;
    if !before.is_empty() && seconds >= 60.0 {
        return None;
    }
    let mut minutes: u64 = 0;
    for (index, part) in before.iter().enumerate() {
        let part = parse_whole_number(part)?;
        if index > 0 && part >= 60 {
            return None;
        }
        minutes = minutes.checked_mul(60)?.checked_add(part)?;
    }
    Some(minutes as f64 * 60.0 + seconds)
}

/// Parses a whole number that has only digits.
///
/// Returns `None` if there is any other character, such as a sign or a space.
/// Also returns `None` if the text is empty or the number does not fit into a
/// `u64`.
pub fn parse_whole_number(digits: &str) -> Option<u64> {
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
