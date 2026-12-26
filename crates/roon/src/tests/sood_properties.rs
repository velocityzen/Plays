use hegel::TestCase;
use hegel::generators::{self as gs, Generator};

use super::*;

/// Properties of any names and values that fit their lengths.
#[hegel::composite]
fn message(tc: &TestCase) -> Message {
    let name = gs::text()
        .min_size(1)
        .max_size(40)
        .filter(|name| name.len() <= 255);
    let value = gs::optional(gs::text().max_size(300));
    Message {
        kind: tc.draw(gs::sampled_from(vec![Kind::Query, Kind::Reply])),
        properties: tc.draw(gs::vecs(hegel::tuples!(name, value)).max_size(8)),
    }
}

#[hegel::test]
fn a_message_written_reads_back_as_it_was(tc: TestCase) {
    let message = tc.draw(message());
    assert_eq!(Message::parse(&message.bytes()), Some(message));
}
