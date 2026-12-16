//! Which rows of a playlist window are picked (`Selection`), kept by what
//! they list as the rows change, and the row the keys are at: a click
//! picks one, ⌘ adds or drops one, and ⇧ picks a run from the row last
//! picked alone; ↑ and ↓ move, ⇧ stretching the run. Each row is known by
//! a key, `K`, that stays with it as rows are moved, added and taken out.

use std::collections::HashSet;
use std::hash::Hash;

/// The rows picked, by their keys.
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
    pub fn is_picked(&self, key: &K) -> bool {
        self.picked.contains(key)
    }

    /// The places among `keys`, the rows' keys in order, of the rows
    /// picked, in order.
    pub fn places(&self, keys: &[K]) -> Vec<usize> {
        (keys.iter().enumerate())
            .filter(|(_, key)| self.picked.contains(key))
            .map(|(at, _)| at)
            .collect()
    }

    /// The place among `keys` of the row the keys are at.
    pub fn lead(&self, keys: &[K]) -> Option<usize> {
        place(keys, self.lead.as_ref())
    }

    /// Pick the row at `at` alone.
    pub fn pick(&mut self, keys: &[K], at: usize) {
        let Some(key) = keys.get(at) else {
            return;
        };
        self.picked = HashSet::from([key.clone()]);
        self.anchor = Some(key.clone());
        self.lead = Some(key.clone());
    }

    /// Pick the row at `at` too, or no longer if it's picked: a click with
    /// ⌘.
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

    /// Pick the run from the row last picked alone to the row at `at`, and
    /// only that: a click with ⇧. With no such row, the row at `at` alone.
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

    /// Move the keys a row `down`, or up, picking the row there alone, or,
    /// `stretching`, the run to it. With the keys at no row, down goes to
    /// the first and up to the last.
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

    pub fn pick_all(&mut self, keys: &[K]) {
        self.picked = keys.iter().cloned().collect();
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Keep only what `keys` still list.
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

/// The row to pick of `len` once those at `taken`, in order, are taken
/// out: the one after the last of them, else the last before it that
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
