use std::io::Cursor;

use super::*;

#[test]
fn a_pairing_message_goes_as_a_frame() {
    let mut sent = Vec::new();
    write_frame(&mut sent, Kind::Setup, b"m1").unwrap();
    write_frame(&mut sent, Kind::Verify, &[]).unwrap();
    assert_eq!(sent, b"S\x00\x02m1V\x00\x00");
    let mut read = Cursor::new(sent);
    assert_eq!(
        read_frame(&mut read).unwrap(),
        Some((Kind::Setup, b"m1".to_vec()))
    );
    assert_eq!(expect(&mut read, Kind::Verify).unwrap(), b"");
    assert_eq!(read_frame(&mut read).unwrap(), None);
}

#[test]
fn a_frame_that_isnt_pairing_or_is_too_long_is_refused() {
    let longest = vec![0; MOST_FRAME];
    let mut sent = Vec::new();
    write_frame(&mut sent, Kind::Setup, &longest).unwrap();
    assert_eq!(
        read_frame(&mut Cursor::new(sent)).unwrap().unwrap().1.len(),
        MOST_FRAME
    );
    assert!(write_frame(&mut Vec::new(), Kind::Setup, &[0; MOST_FRAME + 1]).is_err());

    let too_long = [
        b"S".as_slice(),
        &(MOST_FRAME as u16 + 1).to_be_bytes(),
        &[0; MOST_FRAME + 1],
    ]
    .concat();
    for frame in [
        b"{\"id\":1,\"do\":\"play\"}\n".as_slice(),
        b"GET / HTTP/1.1\r\n",
        &too_long,
        b"S\x00\x05ab",
        b"S\x00",
    ] {
        assert!(read_frame(&mut Cursor::new(frame)).is_err(), "{frame:?}");
    }
    let verify = [b"V\x00\x00".as_slice()].concat();
    assert!(expect(&mut Cursor::new(verify), Kind::Setup).is_err());
    assert!(expect(&mut Cursor::new(Vec::new()), Kind::Setup).is_err());
}

#[test]
fn lines_are_read_one_at_a_time_however_they_come() {
    let mut lines = Lines::new(Cursor::new(b"one\ntwo\n\nthree\n".to_vec()));
    for line in ["one", "two", "", "three"] {
        assert_eq!(lines.next().unwrap().as_deref(), Some(line.as_bytes()));
    }
    assert_eq!(lines.next().unwrap(), None);

    // Cut short by the end, the last isn't a line.
    let mut cut = Lines::new(Cursor::new(b"one\ntw".to_vec()));
    assert!(cut.next().unwrap().is_some());
    assert!(cut.next().is_err());
}

#[test]
fn a_line_past_the_bound_is_refused() {
    let longest = [vec![b'a'; MOST_LINE], b"\nb\n".to_vec()].concat();
    let mut lines = Lines::new(Cursor::new(longest));
    assert_eq!(
        lines.next().unwrap().map(|line| line.len()),
        Some(MOST_LINE)
    );
    assert_eq!(lines.next().unwrap().as_deref(), Some(b"b".as_slice()));

    let longer = [vec![b'a'; MOST_LINE + 1], b"\n".to_vec()].concat();
    assert!(Lines::new(Cursor::new(longer)).next().is_err());
    // Without its line break, it's refused as it's read past the bound,
    // not once it all is.
    let endless = std::io::repeat(b'a');
    assert!(Lines::new(endless).next().is_err());
}

#[test]
fn what_s_written_is_a_line_of_json() {
    let mut sent = Vec::new();
    write_line(&mut sent, &serde_json::json!({"said": "ended"})).unwrap();
    assert_eq!(sent, b"{\"said\":\"ended\"}\n");
}
