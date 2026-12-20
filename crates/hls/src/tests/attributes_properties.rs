use hegel::TestCase;
use hegel::generators as gs;

use super::*;

#[hegel::composite]
fn attribute(tc: &TestCase) -> (String, String) {
    let name = tc.draw(gs::from_regex("[A-Z][A-Z0-9-]{0,10}"));
    let value = if tc.draw(gs::booleans()) {
        format!("\"{}\"", tc.draw(gs::from_regex("[^\"\\r\\n]{0,12}")))
    } else {
        tc.draw(gs::from_regex("[A-Za-z0-9.@x-]{0,12}"))
    };
    (name, value)
}

/// Written as a tag writes them, attributes read back as they were, each
/// value as written.
#[hegel::test]
fn any_attributes_written_read_back_as_they_were(tc: TestCase) {
    let attributes = Attributes(tc.draw(gs::vecs(attribute()).max_size(8)));
    assert_eq!(Attributes::parse(&attributes.to_string()), attributes);
}

/// Whatever a tag holds, its attributes read without a panic, and read
/// again the same once written.
#[hegel::test]
fn any_list_reads_and_reads_again_alike(tc: TestCase) {
    let list = tc.draw(gs::text().max_size(40));
    let attributes = Attributes::parse(&list);
    let again = Attributes::parse(&attributes.to_string());
    assert_eq!(again.iter().count(), attributes.iter().count(), "{list:?}");
}
