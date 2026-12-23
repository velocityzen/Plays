use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// What comes before an episode's number: no digit at its end.
fn before(tc: &TestCase) -> String {
    let text = tc.draw(gs::text().alphabet("Sow E-_. é[]1").max_size(12));
    tc.assume(!text.ends_with(|c: char| c.is_ascii_digit()));
    text
}

/// What comes after an episode's number: no digit at its start.
fn after(tc: &TestCase) -> String {
    let text = tc.draw(gs::text().alphabet("Pilot -_.mkv é2").max_size(12));
    tc.assume(!text.starts_with(|c: char| c.is_ascii_digit()));
    text
}

/// `number` padded with `zeros`.
fn padded(number: u64, zeros: usize) -> String {
    format!("{}{number}", "0".repeat(zeros))
}

#[hegel::test]
fn a_name_one_more_there_and_anything_after_is_the_next_episode(tc: TestCase) {
    let start = before(&tc);
    let number = tc.draw(gs::integers::<u64>().max_value(u64::MAX - 1));
    let zeros = tc.draw(gs::integers::<usize>().max_value(3));
    let next_zeros = tc.draw(gs::integers::<usize>().max_value(3));
    let name = format!("{start}{}{}", padded(number, zeros), after(&tc));
    let next = format!("{start}{}{}", padded(number + 1, next_zeros), after(&tc));
    assert_eq!(
        numbered_after(name.as_bytes(), next.as_bytes()),
        Some(start.len())
    );
    let folder = [name.as_ref(), next.as_ref()];
    assert_eq!(
        next_episode(name.as_ref(), &folder),
        Some(OsStr::new(&next))
    );
}

#[hegel::test]
fn a_name_any_other_number_there_isnt(tc: TestCase) {
    let start = before(&tc);
    let number = tc.draw(gs::integers::<u64>());
    let other = tc.draw(gs::integers::<u64>());
    tc.assume(number.checked_add(1) != Some(other));
    let zeros = tc.draw(gs::integers::<usize>().max_value(3));
    let name = format!("{start}{}{}", padded(number, zeros), after(&tc));
    let next = format!("{start}{other}{}", after(&tc));
    assert_eq!(numbered_after(name.as_bytes(), next.as_bytes()), None);
}

#[hegel::test]
fn no_name_is_its_own_next_episode(tc: TestCase) {
    let name = tc.draw(gs::text().max_size(24));
    assert_eq!(numbered_after(name.as_bytes(), name.as_bytes()), None);
    assert_eq!(next_episode(name.as_ref(), &[name.as_ref()]), None);
}

#[hegel::test]
fn the_next_episode_is_in_the_folder_and_numbered_one_more(tc: TestCase) {
    let names = tc.draw(gs::vecs(gs::text().alphabet("S0E1-2 9.").max_size(8)).max_size(12));
    let name = tc.draw(gs::text().alphabet("S0E1-2 9.").max_size(8));
    // A folder's files, by name, as it's listed.
    let mut all: Vec<&OsStr> = names.iter().map(OsStr::new).collect();
    all.sort();
    if let Some(next) = next_episode(name.as_ref(), &all) {
        assert!(all.contains(&next));
        let numbered = |other: &OsStr| numbered_after(name.as_bytes(), other.as_encoded_bytes());
        let at = numbered(next).expect("numbered one more");
        // None the same further in, and of those as far, the first by name.
        assert!((all.iter()).all(|other| numbered(other).is_none_or(|other| other <= at)));
        let first = all.iter().find(|other| numbered(other) == Some(at));
        assert_eq!(first, Some(&next));
    }
}
