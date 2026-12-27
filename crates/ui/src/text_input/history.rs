//! The undo history of a text field.
//!
//! Characters that the user types one after another are one edit. Characters
//! that the user deletes one after another are also one edit. The history
//! keeps the last 100 edits.

use std::ops::Range;

use gpui::SharedString;

/// The most edits kept to undo.
const MAX_EDITS: usize = 100;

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
    /// Records an edit. Call it before the edit changes the text.
    ///
    /// `held` is the content before the edit. `step` is the typed or deleted
    /// character, or `None` for another edit. If the step continues the
    /// previous one, both are undone together.
    pub fn edit(&mut self, held: Held, step: Option<Step>) {
        self.redo.clear();
        let goes_on = (self.last.zip(step))
            .is_some_and(|(last, step)| last.run == step.run && last.to == step.from);
        self.last = step;
        if goes_on {
            return;
        }
        if self.undo.len() == MAX_EDITS {
            self.undo.remove(0);
        }
        self.undo.push(held);
    }

    /// Returns the content before the last edit, or `None` if there is no edit
    /// to undo.
    ///
    /// `held` is the current content, which [`redo`](Self::redo) can restore.
    pub fn undo(&mut self, held: Held) -> Option<Held> {
        self.last = None;
        let before = self.undo.pop()?;
        self.redo.push(held);
        Some(before)
    }

    /// Returns the content before the last undo, or `None` if there is nothing
    /// to redo.
    ///
    /// `held` is the current content, which [`undo`](Self::undo) can restore.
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
