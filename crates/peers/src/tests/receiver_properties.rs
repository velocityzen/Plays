use hegel::TestCase;
use hegel::generators as gs;

use super::tests::{m1_saying, pair_with_m1, paired_next, receiving};
use super::*;

/// Whether `c` turns the text after it around.
fn turns(c: char) -> bool {
    matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// A name as a sender might say it: any text, or any bytes.
fn said(tc: &TestCase) -> Vec<u8> {
    if tc.draw(gs::weighted_booleans(0.5)) {
        tc.draw(gs::binary().max_size(300))
    } else {
        tc.draw(gs::text().max_size(100)).into_bytes()
    }
}

#[hegel::test]
fn a_name_said_shows_nothing_that_could_mislead(tc: TestCase) {
    let said = said(&tc);
    let Some(name) = said_name(&Tlv::new().byte(Tag::State, 1).with(Tag::Name, &said)) else {
        return;
    };
    assert!(!name.is_empty());
    assert_eq!(name.trim(), name);
    assert!(name.chars().count() <= MOST_NAME, "{name:?}");
    assert!(
        name.chars().all(|c| !c.is_control() && !turns(c)),
        "{name:?}"
    );
}

#[hegel::test]
fn a_plain_name_is_shown_as_said(tc: TestCase) {
    let said =
        tc.draw(gs::from_regex(r"[A-Za-z0-9]([A-Za-z0-9 .'-]{0,62}[A-Za-z0-9])?").fullmatch(true));
    assert_eq!(said_name(&Tlv::new().with(Tag::Name, &said)), Some(said));
}

#[hegel::test(test_cases = 20)]
fn whatever_name_a_sender_says_it_pairs_and_is_kept_by_the_name_shown(tc: TestCase) {
    let said = said(&tc);
    let (_receiver, address, heard) = receiving();
    let shown = pair_with_m1(address, &m1_saying(&said), &heard);
    assert_eq!(paired_next(&heard), shown);
}
