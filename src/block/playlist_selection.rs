//! The selected rows of a playlist window ([`Selection`]), and the row that
//! the arrow keys start from.
//!
//! A click selects one row. A click with ⌘ adds or removes a row. A click with
//! ⇧ selects all rows between the last clicked row and this one. The arrow
//! keys move the selection, and with ⇧ they extend it.
//!
//! Each row has a key, `K`, that stays the same when rows are moved, added or
//! removed. The selection stores these keys.

use std::collections::HashSet;
use std::hash::Hash;

/// The selected rows, stored by their keys.
///
/// Most methods take `keys`, the keys of all rows in order.
#[derive(Clone, Debug)]
pub struct Selection<K> {
    picked: HashSet<K>,
    /// Where a run picked with ⇧ starts: the row last clicked or moved to
    /// without ⇧.
    anchor: Option<K>,
    /// The row the keys are at: the row last clicked or moved to.
    lead: Option<K>,
}

impl<K> Default for Selection<K> {
    fn default() -> Self {
        Self {
            picked: HashSet::new(),
            anchor: None,
            lead: None,
        }
    }
}

impl<K: Clone + Eq + Hash> Selection<K> {
    /// Returns `true` if the row with this key is selected.
    pub fn is_picked(&self, key: &K) -> bool {
        self.picked.contains(key)
    }

    /// Returns the indexes in `keys` of the selected rows, in order.
    pub fn places(&self, keys: &[K]) -> Vec<usize> {
        (keys.iter().enumerate())
            .filter(|(_, key)| self.picked.contains(key))
            .map(|(at, _)| at)
            .collect()
    }

    /// Returns the index in `keys` of the row that was last clicked or reached
    /// with the keys.
    pub fn lead(&self, keys: &[K]) -> Option<usize> {
        place(keys, self.lead.as_ref())
    }

    /// Selects only the row at `at`.
    pub fn pick(&mut self, keys: &[K], at: usize) {
        let Some(key) = keys.get(at) else {
            return;
        };
        self.picked = HashSet::from([key.clone()]);
        self.anchor = Some(key.clone());
        self.lead = Some(key.clone());
    }

    /// Selects the row at `at` too, or removes it from the selection. This is
    /// a click with ⌘.
    pub fn toggle(&mut self, keys: &[K], at: usize) {
        let Some(key) = keys.get(at) else {
            return;
        };
        if !self.picked.remove(key) {
            self.picked.insert(key.clone());
        }
        self.anchor = Some(key.clone());
        self.lead = Some(key.clone());
    }

    /// Selects the rows from the anchor to the row at `at`, and no others.
    /// This is a click with ⇧.
    ///
    /// The anchor is the row that was last clicked or reached without ⇧. If
    /// there is none, only the row at `at` is selected.
    pub fn stretch_to(&mut self, keys: &[K], at: usize) {
        let Some(from) = place(keys, self.anchor.as_ref()) else {
            return self.pick(keys, at);
        };
        let Some(key) = keys.get(at) else {
            return;
        };
        let run = from.min(at)..=from.max(at);
        self.picked = keys[run].iter().cloned().collect();
        self.lead = Some(key.clone());
    }

    /// Moves one row down (`down`) or up, and selects only the row there.
    ///
    /// If `stretching` is `true`, the method selects the rows from the anchor
    /// to that row, as [`stretch_to`](Self::stretch_to) does. If no row was
    /// reached before, it goes to the first row for down, and to the last row
    /// for up.
    pub fn step(&mut self, keys: &[K], down: bool, stretching: bool) {
        let Some(last) = keys.len().checked_sub(1) else {
            return;
        };
        let at = match self.lead(keys) {
            Some(lead) if down => (lead + 1).min(last),
            Some(lead) => lead.saturating_sub(1),
            None if down => 0,
            None => last,
        };
        if stretching {
            self.stretch_to(keys, at);
        } else {
            self.pick(keys, at);
        }
    }

    /// Selects all rows.
    pub fn pick_all(&mut self, keys: &[K]) {
        self.picked = keys.iter().cloned().collect();
    }

    /// Removes the selection, the anchor and the current row.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Removes everything from the selection that is not in `keys`.
    pub fn keep(&mut self, keys: &[K]) {
        let listed: HashSet<&K> = keys.iter().collect();
        self.picked.retain(|key| listed.contains(key));
        for key in [&mut self.anchor, &mut self.lead] {
            if key.as_ref().is_some_and(|key| !listed.contains(key)) {
                *key = None;
            }
        }
    }
}

/// Where `key` is among `keys`.
fn place<K: Eq>(keys: &[K], key: Option<&K>) -> Option<usize> {
    let key = key?;
    keys.iter().position(|listed| listed == key)
}

/// Returns the row to select after the rows at `taken` are removed from a list
/// of `len` rows.
///
/// `taken` must be sorted. The result is an index in the list before the
/// removal. It is the row after the last removed one, or else the last row
/// before it that stays. Returns `None` if `taken` is empty or if no row
/// stays.
pub fn next_after(len: usize, taken: &[usize]) -> Option<usize> {
    let &last = taken.last()?;
    let stays = |at: &usize| taken.binary_search(at).is_err();
    (last + 1 < len)
        .then_some(last + 1)
        .or_else(|| (0..last).rev().find(stays))
}

#[cfg(test)]
#[path = "tests/playlist_selection.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/playlist_selection_properties.rs"]
mod properties;
