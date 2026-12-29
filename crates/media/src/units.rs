//! Numbers as text to show to the user, such as bit rates.

/// Returns a bit rate in bits per second as text, such as `640 kb/s` or
/// `23.9 Mb/s`.
pub fn bit_rate(rate: u64) -> String {
    let bits = rate as f64;
    if bits < 1e3 {
        format!("{rate} b/s")
    } else if bits < 1e6 {
        format!("{} kb/s", decimals(bits / 1e3, 0))
    } else {
        format!("{} Mb/s", decimals(bits / 1e6, 1))
    }
}

/// Returns `value` with up to `places` decimals, without the zeros at the end,
/// such as `23.976` or `48`.
pub fn decimals(value: f64, places: usize) -> String {
    let text = format!("{value:.places$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

#[cfg(test)]
#[path = "tests/units.rs"]
mod tests;
