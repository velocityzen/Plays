use super::*;

/// The keys of five rows.
const KEYS: [char; 5] = ['a', 'b', 'c', 'd', 'e'];

fn picked(selection: &Selection<char>, keys: &[char]) -> String {
    (selection.places(keys).into_iter())
        .map(|at| keys[at])
        .collect()
}

#[test]
fn a_click_picks_a_row_alone_and_one_with_command_adds_or_drops_it() {
    let mut selection = Selection::default();
    assert_eq!(picked(&selection, &KEYS), "");
    selection.pick(&KEYS, 1);
    selection.pick(&KEYS, 3);
    assert_eq!(picked(&selection, &KEYS), "d");
    selection.toggle(&KEYS, 0);
    selection.toggle(&KEYS, 4);
    assert_eq!(picked(&selection, &KEYS), "ade");
    selection.toggle(&KEYS, 3);
    assert_eq!(picked(&selection, &KEYS), "ae");
    assert_eq!(selection.lead(&KEYS), Some(3), "where the keys are");

    // Past the rows, nothing.
    selection.pick(&KEYS, 5);
    selection.toggle(&KEYS, 9);
    assert_eq!(picked(&selection, &KEYS), "ae");
    selection.clear();
    assert_eq!(
        (picked(&selection, &KEYS), selection.lead(&KEYS)),
        (String::new(), None)
    );
}

#[test]
fn shift_picks_the_run_from_the_row_last_picked_alone() {
    let mut selection = Selection::default();
    // With none picked, the row alone.
    selection.stretch_to(&KEYS, 2);
    assert_eq!(picked(&selection, &KEYS), "c");
    selection.stretch_to(&KEYS, 4);
    assert_eq!(picked(&selection, &KEYS), "cde");
    selection.stretch_to(&KEYS, 0);
    assert_eq!(picked(&selection, &KEYS), "abc", "the run to it alone");
    // From the row added with ⌘.
    selection.toggle(&KEYS, 4);
    selection.stretch_to(&KEYS, 3);
    assert_eq!(picked(&selection, &KEYS), "de");
    selection.stretch_to(&KEYS, 7);
    assert_eq!(picked(&selection, &KEYS), "de", "past the rows, nothing");
    selection.pick_all(&KEYS);
    assert_eq!(picked(&selection, &KEYS), "abcde");
}

#[test]
fn up_and_down_move_from_the_first_or_last_and_stop_at_the_ends() {
    let mut selection = Selection::default();
    selection.step(&KEYS, true, false);
    assert_eq!(picked(&selection, &KEYS), "a", "down from none, the first");
    selection.step(&KEYS, false, false);
    assert_eq!(picked(&selection, &KEYS), "a", "no further");
    selection.step(&KEYS, true, true);
    selection.step(&KEYS, true, true);
    assert_eq!(picked(&selection, &KEYS), "abc");
    selection.step(&KEYS, false, true);
    assert_eq!(picked(&selection, &KEYS), "ab", "back");
    selection.step(&KEYS, true, false);
    assert_eq!(picked(&selection, &KEYS), "c", "alone again");

    let mut selection = Selection::default();
    selection.step(&KEYS, false, true);
    assert_eq!(picked(&selection, &KEYS), "e", "up from none, the last");
    selection.step(&KEYS, true, false);
    assert_eq!(picked(&selection, &KEYS), "e", "no further");

    // Among no rows, nothing.
    selection.step(&[], true, false);
    assert_eq!(selection.lead(&[]), None);
}

#[test]
fn picks_stay_with_their_rows_as_rows_move_and_go() {
    let mut selection = Selection::default();
    selection.pick(&KEYS, 1);
    selection.toggle(&KEYS, 3);
    let moved = ['d', 'a', 'b', 'c', 'e'];
    assert_eq!(picked(&selection, &moved), "db");
    assert_eq!(selection.lead(&moved), Some(0));

    let without = ['a', 'c', 'e'];
    selection.keep(&without);
    assert_eq!(picked(&selection, &without), "");
    assert_eq!(selection.lead(&without), None, "gone with its row");
    // ⇧ with the row it ran from gone picks the row alone.
    selection.stretch_to(&without, 2);
    assert_eq!(picked(&selection, &without), "e");
}

#[test]
fn the_row_after_those_taken_out_is_picked_next_else_the_last_before() {
    assert_eq!(next_after(5, &[1]), Some(2));
    assert_eq!(next_after(5, &[0, 2]), Some(3));
    assert_eq!(next_after(5, &[3, 4]), Some(2), "at the end, before");
    assert_eq!(next_after(5, &[0, 2, 4]), Some(3), "between them");
    assert_eq!(next_after(2, &[0, 1]), None, "all of them");
    assert_eq!(next_after(5, &[]), None, "none");
}
