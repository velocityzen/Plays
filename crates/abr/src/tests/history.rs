use super::*;

/// A history of `picks`, each from a version to a version.
fn of(picks: &[(usize, usize)]) -> History {
    let mut history = History::default();
    for &(from, to) in picks {
        history.push(from, to);
    }
    history
}

#[test]
fn one_pick_down_in_8_keeps_it_below_the_version_left() {
    let mut picks = vec![(2, 2); 7];
    picks.push((2, 1));
    assert_eq!(of(&picks).pick(3), Some(1));
}

#[test]
fn fewer_than_8_picks_say_nothing() {
    let picks = [(2, 1); 7];
    assert_eq!(of(&picks).pick(3), None);
}

#[test]
fn picks_that_stay_or_move_up_say_nothing() {
    let mut picks = vec![(2, 2); 6];
    picks.extend([(0, 2), (1, 2)]);
    assert_eq!(of(&picks).pick(3), None);
}

/// Counting from the lightest, picks on a lighter version count with
/// those on the one it says.
#[test]
fn it_counts_from_the_lightest_up() {
    let mut picks = vec![(0, 0); 4];
    picks.extend([(1, 1), (1, 1), (1, 1), (1, 0)]);
    assert_eq!(of(&picks).pick(3), Some(0));
}

/// A version whose own picks didn't move down is where it stays, though
/// the picks below it did.
#[test]
fn a_version_none_left_is_kept() {
    let mut picks = vec![(1, 0), (1, 0)];
    picks.extend([(2, 2); 6]);
    assert_eq!(of(&picks).pick(3), Some(2));
}

#[test]
fn only_the_last_8_picks_count() {
    let mut picks = vec![(2, 1)];
    picks.extend([(2, 2); 8]);
    assert_eq!(of(&picks).pick(3), None);
}

#[test]
fn cleared_it_says_nothing() {
    let mut picks = vec![(2, 2); 7];
    picks.push((2, 1));
    let mut history = of(&picks);
    history.clear();
    assert_eq!(history.pick(3), None);
}

/// Picks on versions it no longer counts, past `versions`, say nothing.
#[test]
fn picks_on_versions_past_those_counted_say_nothing() {
    let picks = [(5, 4); 8];
    assert_eq!(of(&picks).pick(3), None);
}
