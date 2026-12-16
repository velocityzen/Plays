use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::test]
fn bytes_come_back_from_their_digits_of_either_case(tc: TestCase) {
    let bytes = tc.draw(gs::binary().max_size(64));
    assert_eq!(unhex(&hex(&bytes)), Some(bytes.clone()));
    assert_eq!(unhex(&hex(&bytes).to_uppercase()), Some(bytes));
}

/// Text is taken as bytes only if it's hex digits, two a byte, and they
/// are what it says.
#[hegel::test]
fn only_hex_digits_two_a_byte_are_taken(tc: TestCase) {
    let text = tc.draw(hegel::one_of!(
        gs::text().max_size(12),
        gs::from_regex("[0-9a-fA-F+ -]{0,12}"),
    ));
    let digits = text.chars().all(|c| c.is_ascii_hexdigit()) && text.len().is_multiple_of(2);
    match unhex(&text) {
        Some(bytes) => {
            assert!(digits, "{text:?}");
            assert_eq!(hex(&bytes), text.to_lowercase());
        }
        None => assert!(!digits, "{text:?}"),
    }
}
