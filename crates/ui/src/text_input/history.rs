//! What a text field's edits are undone and done again to. Characters typed
//! one after another are one edit, as are those erased one after another.

use std::ops::Range;

use gpui::SharedString;

/// The most edits kept to undo.
const MOST: usize = 100;

/// What a field held before an edit, or after one undone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Held {
    pub content: SharedString,
    pub selected: Range<usize>,
}

/// An edit that goes on from the one before it, if that was the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Run {
    /// A character typed.
    Typed,
    /// A character erased.
    Erased,
}

/// An edit of a run: where the cursor was before it, and is after it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Step {
    pub run: Run,
    pub from: usize,
    pub to: usize,
}

#[derive(Default)]
pub(super) struct History {
    undo: Vec<Held>,
    redo: Vec<Held>,
    /// The last edit, if one can go on from it.
    last: Option<Step>,
}

impl History {
    /// An edit is about to change what's `held`: `step`, if it's one of a
    /// run.
    pub fn edit(&mut self, held: Held, step: Option<Step>) {
        self.redo.clear();
        let goes_on = (self.last.zip(step))
            .is_some_and(|(last, step)| last.run == step.run && last.to == step.from);
        self.last = step;
        if goes_on {
            return;
        }
        if self.undo.len() == MOST {
            self.undo.remove(0);
        }
        self.undo.push(held);
    }

    /// What was held before the last edit, given what's `held` now.
    pub fn undo(&mut self, held: Held) -> Option<Held> {
        self.last = None;
        let before = self.undo.pop()?;
        self.redo.push(held);
        Some(before)
    }

    /// What was held before the last undo, given what's `held` now.
    pub fn redo(&mut self, held: Held) -> Option<Held> {
        self.last = None;
        let after = self.redo.pop()?;
        self.undo.push(held);
        Some(after)
    }
}

#[cfg(test)]
#[path = "tests/history.rs"]
mod tests;
