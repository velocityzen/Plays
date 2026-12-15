use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// 0xRRGGBB as ASS's 0xBBGGRR.
fn swapped(rgb: u32) -> u32 {
    (rgb >> 16) | (rgb & 0xFF_00) | (rgb & 0xFF) << 16
}

#[hegel::test]
fn hex_colours_read_back_in_asss_order_their_alpha_passed_over(tc: TestCase) {
    let rgb = tc.draw(gs::integers::<u32>().max_value(0xFF_FFFF));
    let alpha = tc.draw(gs::integers::<u8>());
    let after = tc.draw(gs::sampled_from(vec!["", "\"", " size=2", ">x"]));
    for written in [
        format!("#{rgb:06x}{after}"),
        format!("##{rgb:06X}{after}"),
        format!("0x{rgb:06x}{after}"),
        format!("{rgb:06x}{alpha:02x}{after}"),
        format!("#{rgb:06x}@0.5{after}"),
    ] {
        assert_eq!(parse(&written), Some(swapped(rgb)), "{written}");
    }
}

#[hegel::test]
fn any_value_is_a_colour_of_24_bits_or_none(tc: TestCase) {
    let value = tc.draw(gs::text().max_size(16));
    if let Some(bgr) = parse(&value) {
        assert!(bgr <= 0xFF_FFFF, "{value}");
    }
}

/// Hex digits, past a `#`, `#`s or `0x` or not, are a color if there are
/// six or eight of them, the last two an alpha passed over.
#[hegel::test]
fn hex_digits_are_a_colour_if_six_or_eight(tc: TestCase) {
    let before = tc.draw(gs::sampled_from(vec!["", "#", "##", "0x"]));
    let digits = tc.draw(gs::from_regex(r"[0-9a-fA-F]{0,10}").fullmatch(true));
    let after = tc.draw(gs::sampled_from(vec!["", "\"", " size=2", ">x"]));
    let read = parse(&format!("{before}{digits}{after}"));
    assert_eq!(
        read.is_some(),
        matches!(digits.len(), 6 | 8),
        "{before}{digits}"
    );
    if let Some(read) = read {
        let rgb = u32::from_str_radix(&digits[..6], 16).unwrap();
        assert_eq!(read, swapped(rgb));
    }
}
