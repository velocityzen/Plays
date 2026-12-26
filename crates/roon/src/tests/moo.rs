use serde_json::json;

use super::*;

#[test]
fn a_request_is_written_as_the_server_reads_it() {
    let request = Message::request(3, "service:1/do", json!({"a": 1}));
    assert_eq!(
        String::from_utf8(request.bytes()).unwrap(),
        "MOO/1 REQUEST service:1/do\nRequest-Id: 3\nContent-Length: 7\n\
         Content-Type: application/json\n\n{\"a\":1}"
    );
}

#[test]
fn one_with_no_body_says_nothing_of_one() {
    let answer = Message::complete(8, "Success", Value::Null);
    assert_eq!(answer.bytes(), b"MOO/1 COMPLETE Success\nRequest-Id: 8\n\n");
    assert_eq!(Message::parse(&answer.bytes()), Ok(answer));
}

#[test]
fn headers_are_read_whatever_their_case_and_order() {
    let read = Message::parse(
        b"MOO/1 CONTINUE Changed\nLogging: quiet\ncontent-type: application/json\n\
          REQUEST-ID:12\nContent-Length: 2\n\n{}",
    );
    let changed = Message::new(Verb::Continue, "Changed", 12, json!({}));
    assert_eq!(read, Ok(changed));
}

#[test]
fn a_body_that_isnt_json_is_let_be() {
    let read = Message::parse(
        b"MOO/1 COMPLETE Success\nRequest-Id: 1\nContent-Type: image/png\n\n\x89PNG\n\n",
    );
    assert_eq!(read, Ok(Message::complete(1, "Success", Value::Null)));
}

#[test]
fn what_isnt_a_message_is_said_to_be_wrong() {
    for (bytes, why) in [
        (&b""[..], "no end"),
        (b"MOO/1 REQUEST x\nRequest-Id: 1\n", "no end"),
        (b"\xff\n\n", "isn't text"),
        (b"MOO/2 REQUEST x\nRequest-Id: 1\n\n", "starting"),
        (b"MOO/1 REQUEST\nRequest-Id: 1\n\n", "starting"),
        (b"MOO/1 SHOUT x\nRequest-Id: 1\n\n", "SHOUT"),
        (b"MOO/1 REQUEST x\n\n", "Request-Id"),
        (b"MOO/1 REQUEST x\nRequest-Id: one\n\n", "Request-Id"),
        (
            b"MOO/1 REQUEST x\nRequest-Id: 1\nContent-Type: application/json\n\n{",
            "body",
        ),
    ] {
        let wrong = Message::parse(bytes).unwrap_err();
        assert!(wrong.contains(why), "{wrong}");
    }
}
