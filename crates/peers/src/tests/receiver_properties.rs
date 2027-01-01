use hegel::TestCase;

use super::tests::{m1_saying, pair_with_m1, paired_next, receiving};
use crate::setup::properties::said;

#[hegel::test(test_cases = 20)]
fn whatever_name_a_sender_says_it_pairs_and_is_kept_by_the_name_shown(tc: TestCase) {
    let said = said(&tc);
    let (_receiver, address, heard) = receiving();
    let shown = pair_with_m1(address, &m1_saying(&said), &heard);
    assert_eq!(paired_next(&heard), shown);
}
