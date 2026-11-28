//! UTF-16, as TTML documents and MP4 timed text samples may be written.

/// The text `bytes` are, each two a unit as `unit` reads them, big- or
/// little-endian: a lone surrogate replaced, an odd last byte dropped.
pub(crate) fn decode(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    char::decode_utf16(bytes.as_chunks::<2>().0.iter().map(|pair| unit(*pair)))
        .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
        .collect()
}

/// The text after the byte order mark `bytes` start with; none where they
/// start with none.
pub(crate) fn marked(bytes: &[u8]) -> Option<String> {
    match bytes {
        [0xFE, 0xFF, rest @ ..] => Some(decode(rest, u16::from_be_bytes)),
        [0xFF, 0xFE, rest @ ..] => Some(decode(rest, u16::from_le_bytes)),
        _ => None,
    }
}

#[cfg(test)]
#[path = "tests/utf16.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/utf16_properties.rs"]
mod properties;
