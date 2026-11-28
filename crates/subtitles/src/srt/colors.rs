//! `<font color>`'s colors, as FFmpeg reads them (`av_parse_color`): a
//! name, or hex digits, past a `#` or `0x`.

use crate::css::named;

/// The color `value` starts with, up to a quote, space or `>`, as
/// 0xBBGGRR: ASS's order.
pub(super) fn parse(value: &str) -> Option<u32> {
    // FFmpeg keeps one of a run of `#`s.
    let sharps = value.bytes().take_while(|byte| *byte == b'#').count();
    let value = &value[sharps.saturating_sub(1)..];
    let end = value.find(['"', ' ', '>']).unwrap_or(value.len());
    let value = &value[..end];
    let (hex, digits) = match value.strip_prefix('#') {
        Some(digits) => (true, digits),
        None => match value.strip_prefix("0x") {
            Some(digits) => (true, digits),
            None => (false, value),
        },
    };
    // Its alpha, past an `@`, which text has none of.
    let digits = digits.split_once('@').map_or(digits, |(color, _)| color);
    let rgb = if hex || digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        let rgba = u32::from_str_radix(digits, 16).ok()?;
        match digits.len() {
            6 => rgba,
            8 => rgba >> 8,
            _ => return None,
        }
    } else {
        named(digits)?
    };
    Some((rgb >> 16) | (rgb & 0xFF_00) | (rgb & 0xFF) << 16)
}

#[cfg(test)]
#[path = "tests/colors.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/colors_properties.rs"]
mod properties;
