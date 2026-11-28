use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::test]
fn text_reads_back_as_written_big_or_little_endian(tc: TestCase) {
    let text = tc.draw(gs::text().max_size(40));
    let big: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let little: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    assert_eq!(decode(&big, u16::from_be_bytes), text);
    assert_eq!(decode(&little, u16::from_le_bytes), text);
    assert_eq!(
        marked(&[&[0xFE, 0xFF][..], &big].concat()),
        Some(text.clone())
    );
    assert_eq!(marked(&[&[0xFF, 0xFE][..], &little].concat()), Some(text));
}

#[hegel::test]
fn any_bytes_are_a_character_at_most_for_each_two(tc: TestCase) {
    let bytes = tc.draw(gs::binary().max_size(40));
    let text = decode(&bytes, u16::from_be_bytes);
    assert!(text.chars().count() <= bytes.len() / 2);
    // An odd last byte makes no difference.
    let even = &bytes[..bytes.len() / 2 * 2];
    assert_eq!(decode(even, u16::from_be_bytes), text);
    let marked_too = matches!(bytes.as_slice(), [0xFE, 0xFF, ..] | [0xFF, 0xFE, ..]);
    assert_eq!(marked(&bytes).is_some(), marked_too);
}
