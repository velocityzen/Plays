use super::*;

#[test]
fn colors_are_read_as_ffmpeg_reads_them() {
    // Names in any case, hex digits past `#` or `0x` or alone; as ASS's
    // 0xBBGGRR.
    assert_eq!(parse("red"), Some(0x0000FF));
    assert_eq!(parse("YellowGreen\" size=1"), Some(0x32CD9A));
    assert_eq!(parse("aliceblue>"), Some(0xFFF8F0));
    assert_eq!(parse("#123456"), Some(0x563412));
    assert_eq!(parse("###123456 x"), Some(0x563412));
    assert_eq!(parse("0xABCDEF"), Some(0xEFCDAB));
    assert_eq!(parse("abcdef"), Some(0xEFCDAB));
    assert_eq!(parse("12345678"), Some(0x563412), "past its alpha");
    assert_eq!(parse("red@0.5"), Some(0x0000FF));
    assert_eq!(parse("#red"), None);
    assert_eq!(parse("12345"), None);
    assert_eq!(parse("nope"), None);
    assert_eq!(parse(""), None);
    assert!(
        NAMES
            .windows(2)
            .all(|pair| pair[0].0.to_ascii_lowercase() < pair[1].0.to_ascii_lowercase())
    );
}
