use super::*;

#[test]
fn units_are_read_big_or_little_endian_a_lone_surrogate_replaced() {
    let units = "H\u{e9}\u{1F600}".encode_utf16();
    let big: Vec<u8> = units.clone().flat_map(u16::to_be_bytes).collect();
    let little: Vec<u8> = units.flat_map(u16::to_le_bytes).collect();
    assert_eq!(decode(&big, u16::from_be_bytes), "H\u{e9}\u{1F600}");
    assert_eq!(decode(&little, u16::from_le_bytes), "H\u{e9}\u{1F600}");
    // An odd last byte dropped.
    assert_eq!(
        decode(&[&big[..], &[0]].concat(), u16::from_be_bytes),
        "H\u{e9}\u{1F600}"
    );
    assert_eq!(
        decode(&[0xD8, 0x3D, 0, b'H'], u16::from_be_bytes),
        "\u{FFFD}H"
    );
    assert_eq!(decode(&[], u16::from_be_bytes), "");
}

#[test]
fn text_is_utf_16_after_a_byte_order_mark_alone() {
    assert_eq!(marked(&[0xFE, 0xFF, 0, b'H']).as_deref(), Some("H"));
    assert_eq!(marked(&[0xFF, 0xFE, b'H', 0]).as_deref(), Some("H"));
    assert_eq!(marked(&[0xFE, 0xFF]).as_deref(), Some(""));
    assert_eq!(marked(&[0, b'H']), None);
    assert_eq!(marked(&[0xEF, 0xBB, 0xBF, b'H']), None);
    assert_eq!(marked(&[0xFE]), None);
    assert_eq!(marked(&[]), None);
}
