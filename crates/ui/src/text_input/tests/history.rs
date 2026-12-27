use super::*;

fn held(content: &str) -> Held {
    Held {
        content: content.to_owned().into(),
        selected: content.len()..content.len(),
    }
}

/// A character typed at `from`.
fn typed(from: usize) -> Option<Step> {
    Some(Step {
        run: Run::Typed,
        from,
        to: from + 1,
    })
}

/// The character before `from` erased.
fn erased(from: usize) -> Option<Step> {
    Some(Step {
        run: Run::Erased,
        from,
        to: from - 1,
    })
}

#[test]
fn edits_are_undone_from_the_last_and_done_again_in_order() {
    let mut history = History::default();
    history.edit(held(""), None);
    history.edit(held("one"), None);
    assert_eq!(history.undo(held("one two")), Some(held("one")));
    assert_eq!(history.undo(held("one")), Some(held("")));
    assert_eq!(history.undo(held("")), None, "nothing before that");
    assert_eq!(history.redo(held("")), Some(held("one")));
    assert_eq!(history.redo(held("one")), Some(held("one two")));
    assert_eq!(history.redo(held("one two")), None);
}

#[test]
fn an_edit_after_an_undo_leaves_nothing_to_do_again() {
    let mut history = History::default();
    history.edit(held(""), None);
    history.undo(held("one"));
    history.edit(held(""), None);
    assert_eq!(history.redo(held("two")), None);
    assert_eq!(history.undo(held("two")), Some(held("")));
}

#[test]
fn a_run_is_one_edit_till_the_cursor_moves_or_it_is_another_kind() {
    let mut history = History::default();
    history.edit(held(""), typed(0));
    history.edit(held("a"), typed(1));
    // Typed elsewhere.
    history.edit(held("ab"), typed(0));
    // Erased from where that left the cursor.
    history.edit(held("cab"), erased(1));
    assert_eq!(history.undo(held("ab")), Some(held("cab")));
    assert_eq!(history.undo(held("cab")), Some(held("ab")));
    assert_eq!(history.undo(held("ab")), Some(held("")), "both typed");
}

#[test]
fn what_is_typed_after_an_undo_is_an_edit_of_its_own() {
    let mut history = History::default();
    history.edit(held(""), typed(0));
    history.edit(held("a"), None);
    history.undo(held("a pasted"));
    history.edit(held("a"), typed(1));
    assert_eq!(history.undo(held("ab")), Some(held("a")));
}

#[test]
fn only_the_last_edits_are_kept() {
    let mut history = History::default();
    for edit in 0..MAX_EDITS + 5 {
        history.edit(held(&edit.to_string()), None);
    }
    let undone = std::iter::from_fn(|| history.undo(held(""))).collect::<Vec<_>>();
    assert_eq!(undone.len(), MAX_EDITS);
    assert_eq!(undone.last(), Some(&held("5")), "the first ones gone");
}
