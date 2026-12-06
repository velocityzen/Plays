//! A time typed, as the command line and Go to… take it: in seconds, or
//! minutes and seconds, or hours, minutes and seconds.

/// The seconds `given` says: 90 or 90.5; minutes and seconds, 1:30; or
/// hours, minutes and seconds, 1:02:03.5. Only seconds have a fraction,
/// and after the first, each is under 60.
pub fn clock(given: &str) -> Option<f64> {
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
    let mut minutes = 0;
    for (index, part) in before.iter().enumerate() {
        let part = whole(part)?;
        if index > 0 && part >= 60 {
            return None;
        }
        minutes = minutes * 60 + part;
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
