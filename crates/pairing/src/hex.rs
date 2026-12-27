//! Converts bytes to and from hexadecimal text, and creates random UUIDs.

/// Converts `bytes` to lowercase hexadecimal text.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Converts hexadecimal text to bytes. The digits can be uppercase or
/// lowercase.
///
/// Returns `None` if the text has an odd length, or if it contains anything
/// other than hexadecimal digits.
pub fn unhex(text: &str) -> Option<Vec<u8>> {
    let digits = text
        .chars()
        .map(|digit| {
            digit
                .to_digit(16)
                .and_then(|digit| u8::try_from(digit).ok())
        })
        .collect::<Option<Vec<u8>>>()?;
    if !digits.len().is_multiple_of(2) {
        return None;
    }
    Some(digits.chunks(2).map(|two| (two[0] << 4) | two[1]).collect())
}

/// Returns a random UUID (version 4) in uppercase.
pub fn uuid() -> String {
    let mut bytes: [u8; 16] = rand::random();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = hex(&bytes).to_uppercase();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

#[cfg(test)]
#[path = "tests/hex_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/hex.rs"]
mod tests;
