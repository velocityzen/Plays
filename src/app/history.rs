//! The order in which things were in front, such as windows or the blocks of a
//! window.
//!
//! [`FocusHistory`] returns the last one that was in front
//! ([`recent`](FocusHistory::recent)), or goes back one step at a time
//! ([`back`](FocusHistory::back)). A thing that comes back to the front is the
//! newest entry again, as on a desktop. The history is therefore not an undo
//! list.

/// A history of the things that were in front, and the current walk back
/// through it.
#[derive(Debug)]
pub struct FocusHistory<T> {
    count: u64,
    fronts: Vec<(T, u64)>,
    walk: Option<Walk<T>>,
}

/// A walk back: what it last went to, and when that was in front before.
/// Only those in front before then are further back, so a walk goes to
/// each once.
#[derive(Clone, Copy, Debug)]
struct Walk<T> {
    at: T,
    before: u64,
}

impl<T> Default for FocusHistory<T> {
    fn default() -> Self {
        Self {
            count: 0,
            fronts: Vec::new(),
            walk: None,
        }
    }
}

impl<T: Copy + PartialEq> FocusHistory<T> {
    /// Records that `front` came to the front.
    ///
    /// Call this each time something comes to the front. It ends a walk back
    /// that did not lead to `front`. Entries for which `gone` returns `true`
    /// are removed.
    pub fn note(&mut self, front: T, gone: impl Fn(T) -> bool) {
        if self.walk.as_ref().is_some_and(|walk| walk.at != front) {
            self.walk = None;
        }
        self.count += 1;
        self.fronts
            .retain(|&(other, _)| other != front && !gone(other));
        self.fronts.push((front, self.count));
    }

    /// Returns all entries, starting with the one that was in front last.
    pub fn newest_first(&self) -> impl Iterator<Item = T> + '_ {
        self.fronts.iter().rev().map(|&(each, _)| each)
    }

    /// Returns the entry that was in front last, without `front` itself.
    ///
    /// Only entries for which `open` returns `true` count. Returns `None` if
    /// there is none.
    pub fn recent(&self, front: Option<T>, open: impl Fn(T) -> bool) -> Option<T> {
        self.last_before(u64::MAX, front, &open)
    }

    /// Returns the entry that was in front before `front`, and records it as
    /// the next step of the walk.
    ///
    /// If `walking` is `true` and `front` is the last step of the walk, the
    /// walk continues to the entry before that. Otherwise a new walk starts.
    /// Only entries for which `open` returns `true` count. The caller must
    /// bring the result to the front and then call [`note`](Self::note).
    pub fn back(&mut self, front: Option<T>, walking: bool, open: impl Fn(T) -> bool) -> Option<T> {
        let before = self
            .walk
            .as_ref()
            .filter(|walk| walking && Some(walk.at) == front)
            .map_or(u64::MAX, |walk| walk.before);
        let (at, when) = self.last_before(before, front, &open).map(|at| {
            let when = self.when(at).unwrap_or(0);
            (at, when)
        })?;
        self.walk = Some(Walk { at, before: when });
        Some(at)
    }

    fn when(&self, of: T) -> Option<u64> {
        self.fronts
            .iter()
            .find(|&&(other, _)| other == of)
            .map(|&(_, when)| when)
    }

    /// The newest in front before `before`, but `front`, of those `open`.
    fn last_before(&self, before: u64, front: Option<T>, open: &impl Fn(T) -> bool) -> Option<T> {
        self.fronts
            .iter()
            .filter(|&&(one, when)| when < before && Some(one) != front && open(one))
            .max_by_key(|&&(_, when)| when)
            .map(|&(one, _)| one)
    }
}

#[cfg(test)]
#[path = "tests/history.rs"]
mod tests;
