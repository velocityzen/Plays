use super::*;

#[test]
fn writes_bits_as_an_rpu_has_them() {
    let mut bits = Bits::default();
    bits.put(0b101, 3);
    bits.ue(0);
    bits.ue(4);
    bits.se(-2);
    bits.align();
    // 101, 1, 00101, 00101, then nothing to the byte.
    assert_eq!(bits.bytes, [0b1011_0010, 0b1001_0100]);
    let mut bits = Bits::default();
    bits.coefficient(3 << (DENOM - 1), true);
    // 1.5: a whole 1, se 010, then a half in 23 bits.
    assert_eq!(bits.bytes, [0b0101_0000, 0, 0, 0]);
    assert_eq!(bits.used, 26 % 8);
    let mut bits = Bits::default();
    bits.coefficient(-(1 << (DENOM - 1)), true);
    // -0.5: a whole -1, se 011, then a half.
    assert_eq!(bits.bytes, [0b0111_0000, 0, 0, 0]);
    assert_eq!(crc32(b"123456789"), 0x0376_e6e7, "CRC-32/MPEG-2's check");
}
