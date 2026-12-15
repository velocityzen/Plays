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

/// A lone half of a surrogate pair, between two characters, is the
/// replacement character there.
#[hegel::test]
fn a_lone_surrogate_is_read_as_the_replacement_character(tc: TestCase) {
    let text = tc.draw(gs::text().max_size(20));
    let at = tc.draw(gs::integers::<usize>().max_value(text.chars().count()));
    let lone = tc.draw(gs::integers::<u16>().min_value(0xD800).max_value(0xDFFF));
    let (before, after): (String, String) = (
        text.chars().take(at).collect(),
        text.chars().skip(at).collect(),
    );
    let units: Vec<u16> = before
        .encode_utf16()
        .chain([lone])
        .chain(after.encode_utf16())
        .collect();
    let big: Vec<u8> = units.iter().flat_map(|unit| unit.to_be_bytes()).collect();
    let little: Vec<u8> = units.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    let expected = format!("{before}\u{FFFD}{after}");
    assert_eq!(decode(&big, u16::from_be_bytes), expected);
    assert_eq!(decode(&little, u16::from_le_bytes), expected);
}
