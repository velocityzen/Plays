use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Text of what addresses are made of, and what stands between them.
fn text(tc: &TestCase) -> String {
    let parts = [
        "/", "~/", "~", "https://", "file://", "a", "é", ".", "'", "\"", ",", " ", "\t", "\n",
        "\r\n", ":",
    ];
    tc.draw(gs::vecs(gs::sampled_from(parts.to_vec())).max_size(16))
        .concat()
}

#[hegel::test]
fn addresses_written_a_line_each_are_split_the_same_again(tc: TestCase) {
    let text = text(&tc);
    let addresses = split(&text);
    assert_eq!(split(&addresses.join("\n")), addresses, "{text:?}");
}

#[hegel::test]
fn nothing_but_what_separates_them_is_left_out(tc: TestCase) {
    let text = text(&tc);
    let mut rest = text.as_str();
    for address in split(&text) {
        assert!(!address.is_empty(), "{text:?}");
        assert!(!address.contains(['\n', '\r']), "{address:?}");
        let at = rest.find(address).expect("in order");
        assert!(rest[..at].chars().all(separates), "{text:?}");
        rest = &rest[at + address.len()..];
    }
    assert!(rest.chars().all(separates), "{text:?}");
}

#[hegel::test]
fn any_text_is_read_or_refused(tc: TestCase) {
    let text = tc.draw(gs::text());
    match sources(&text) {
        Ok(sources) => assert_eq!(sources.len(), split(&text).len()),
        Err(why) => assert!(!why.is_empty()),
    }
}
