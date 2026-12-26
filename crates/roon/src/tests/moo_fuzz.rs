use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// A message's pieces, right and wrong.
const PIECES: &[&str] = &[
    "MOO/1 ",
    "REQUEST ",
    "CONTINUE ",
    "COMPLETE ",
    "Success",
    "\n",
    "\n\n",
    "Request-Id: ",
    "18446744073709551616",
    "7",
    "Content-Type: application/json",
    "Content-Length: 99",
    ":",
    "{\"a\":[1,2]}",
    "[[[[",
    "\r\n",
];

#[hegel::test]
fn any_bytes_are_read_or_refused_without_panicking(tc: TestCase) {
    let mut bytes = Vec::new();
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(24)) {
        if tc.draw(gs::weighted_booleans(0.8)) {
            bytes.extend(tc.draw(gs::sampled_from(PIECES)).as_bytes());
        } else {
            bytes.extend(tc.draw(gs::binary().max_size(8)));
        }
    }
    if let Ok(message) = Message::parse(&bytes) {
        assert_eq!(Message::parse(&message.bytes()), Ok(message));
    }
}
