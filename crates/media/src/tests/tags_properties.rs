use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// A place is read back however it's written: with zeros before it, and
/// with how many there are after it.
#[hegel::test(test_cases = 300)]
fn a_place_is_read_as_it_was_written(tc: TestCase) {
    let at = tc.draw(gs::integers::<u32>().min_value(1));
    let zeros = "0".repeat(tc.draw(gs::integers::<usize>().max_value(4)));
    let of = tc.draw(gs::optional(gs::integers::<u32>()));
    let written = match of {
        Some(of) => format!("{zeros}{at}/{of}"),
        None => format!("{zeros}{at}"),
    };
    assert_eq!(place(&written), Some(at), "{written:?}");
}

/// Whatever a tag says is read or not, but breaks nothing: a year has four
/// figures at most, and neither is 0.
#[hegel::test(test_cases = 500)]
fn any_text_is_a_place_or_a_year_or_neither(tc: TestCase) {
    let near = gs::from_regex(r"[0-9 /:T\-]{0,12}.{0,2}");
    let text = if tc.draw(gs::booleans()) {
        tc.draw(near)
    } else {
        tc.draw(gs::text().max_size(20))
    };
    assert_ne!(place(&text), Some(0), "{text:?}");
    assert!(
        year(&text).is_none_or(|year| (1..=9999).contains(&year)),
        "{text:?}"
    );
}
