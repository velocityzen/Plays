use super::*;

#[test]
fn a_tracks_private_data_is_a_webvtt_header() {
    for header in [
        &b"WEBVTT"[..],
        b"WEBVTT\n\nSTYLE",
        b"WEBVTT - x",
        b"WEBVTT\tx",
        b"WEBVTT\r\n",
    ] {
        assert!(is_header(header), "{header:?}");
    }
    for not in [
        &b""[..],
        b"WEBVT",
        b"WEBVTTX",
        b"webvtt",
        b"\xEF\xBB\xBFWEBVTT",
    ] {
        assert!(!is_header(not), "{not:?}");
    }
    let read = header(b"WEBVTT\n\nSTYLE\n::cue { color: red }\n");
    assert_eq!(
        read.text("a", None, None).unwrap().spans[0].color,
        Some(0xFF_00_00)
    );
}

#[test]
fn a_blocks_addition_is_its_settings_then_its_identifier() {
    assert_eq!(
        addition("line:0 align:start\nhello\nNOTE x"),
        (Some("line:0 align:start"), Some("hello"))
    );
    assert_eq!(addition("\nhello"), (None, Some("hello")));
    assert_eq!(addition("line:0\r\n\r\n"), (Some("line:0"), None));
    assert_eq!(addition("line:0"), (Some("line:0"), None));
    assert_eq!(addition(""), (None, None));
    assert_eq!(ADDITION, 1);
}
