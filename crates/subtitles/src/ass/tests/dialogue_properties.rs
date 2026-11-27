use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::test]
fn any_dialogue_line_gives_text_it_ends_with(tc: TestCase) {
    let line = tc.draw(gs::text());
    assert!(line.ends_with(Dialogue::parse(&line).text));
}
