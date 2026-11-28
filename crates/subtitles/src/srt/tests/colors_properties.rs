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
