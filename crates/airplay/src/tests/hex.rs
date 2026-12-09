use super::*;

#[test]
fn bytes_are_written_two_digits_each_and_read_back_of_either_case() {
    assert_eq!(hex(&[0x00, 0x0f, 0xa5, 0xff]), "000fa5ff");
    assert_eq!(hex(&[]), "");
    assert_eq!(unhex("000fa5ff"), Some(vec![0x00, 0x0f, 0xa5, 0xff]));
    assert_eq!(unhex("000FA5Ff"), Some(vec![0x00, 0x0f, 0xa5, 0xff]));
    assert_eq!(unhex(""), Some(Vec::new()));
}

/// Anything but hex digits, two a byte, isn't taken: a digit left over, a
/// sign, space, or a letter past F.
#[test]
fn what_isnt_hex_digits_two_a_byte_isnt_taken() {
    for text in [
        "abc", "0", "+f+f", "-1", " 0f", "0f ", "0g", "zz", "éé", "0x0f",
    ] {
        assert_eq!(unhex(text), None, "{text:?}");
    }
}

/// A UUID as written: upper-case digits in groups of 8, 4, 4, 4 and 12,
/// version 4, of RFC 4122's variant, and another each time.
#[test]
fn a_uuid_is_random_version_4_and_upper_case() {
    let uuid = uuid();
    let groups: Vec<usize> = uuid.split('-').map(str::len).collect();
    assert_eq!(groups, [8, 4, 4, 4, 12], "{uuid}");
    assert!(
        uuid.chars()
            .all(|c| c == '-' || c.is_ascii_digit() || c.is_ascii_uppercase()),
        "{uuid}"
    );
    assert!(unhex(&uuid.replace('-', "")).is_some_and(|bytes| bytes.len() == 16));
    assert_eq!(uuid.as_bytes()[14], b'4', "{uuid}");
    assert!(
        matches!(uuid.as_bytes()[19], b'8' | b'9' | b'A' | b'B'),
        "{uuid}"
    );
    assert!((0..8).all(|_| super::uuid() != uuid), "another each time");
}
