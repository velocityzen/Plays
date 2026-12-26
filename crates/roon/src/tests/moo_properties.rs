use hegel::TestCase;
use hegel::generators::{self as gs, Generator};
use serde_json::json;

use super::*;

#[hegel::test]
fn a_message_written_reads_back_as_it_was(tc: TestCase) {
    let body = hegel::one_of!(
        gs::just(Value::Null),
        gs::text().map(Value::from),
        gs::vecs(gs::text()).map(|lines| json!({"lines": lines})),
    );
    let message = Message {
        verb: tc.draw(gs::sampled_from(vec![
            Verb::Request,
            Verb::Continue,
            Verb::Complete,
        ])),
        name: tc.draw(gs::text().filter(|name| !name.contains('\n'))),
        id: tc.draw(gs::integers::<u64>()),
        body: tc.draw(body),
    };
    assert_eq!(Message::parse(&message.bytes()), Ok(message));
}
