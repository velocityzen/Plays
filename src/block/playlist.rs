//! A block's playlist: files opened at once, played one after another in
//! it, as Settings → Playback can have them, or put together in its
//! playlist window; and which of them plays. One taken out of it while it
//! plays plays on, out of it, where it was, and the playlist goes on from
//! there once it ends.

use crate::media::Source;

#[derive(Clone, PartialEq)]
pub struct Playlist {
    sources: Vec<Source>,
    /// Where the one playing is in it; or, once it's taken out, how many
    /// are before where it was.
    at: usize,
    /// The one playing is in it, at `at`.
    playing_in_it: bool,
}

/// Where the one playing is in a playlist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// In it, at this place, from 0.
    In(usize),
    /// Out of it, taken out as it played, after this many in it.
    After(usize),
}

impl Playlist {
    /// `sources`, to play one after another from the first; none for
    /// fewer than two.
    pub fn new(sources: Vec<Source>) -> Option<Self> {
        (sources.len() > 1).then(|| Self::playing(sources, 0))
    }

    /// `sources`, the one at `at` playing.
    pub fn playing(sources: Vec<Source>, at: usize) -> Self {
        debug_assert!(at < sources.len(), "the one playing is in it");
        Self {
            sources,
            at,
            playing_in_it: true,
        }
    }

    /// What it lists, in order.
    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    /// Where the one playing is in it.
    pub fn place(&self) -> Place {
        if self.playing_in_it {
            Place::In(self.at)
        } else {
            Place::After(self.at)
        }
    }

    /// Whether it says no more than its block does alone: nothing, or the
    /// one playing alone.
    pub fn says_nothing(&self) -> bool {
        self.sources.is_empty() || (self.sources.len() == 1 && self.playing_in_it)
    }

    /// The one before (`-1`) or after (`1`) the one playing, if there is.
    pub fn beside(&self, direction: i32) -> Option<&Source> {
        self.sources.get(self.beside_at(direction)?)
    }

    fn beside_at(&self, direction: i32) -> Option<usize> {
        if direction < 0 {
            self.at.checked_sub(1)
        } else if self.playing_in_it {
            Some(self.at + 1)
        } else {
            Some(self.at)
        }
    }

    /// Move on to the one before (`-1`) or after (`1`), if there is, to
    /// play it.
    pub fn step(&mut self, direction: i32) -> Option<Source> {
        self.play(self.beside_at(direction)?)
    }

    /// Move on to the one at `at`, if there is, to play it.
    pub fn play(&mut self, at: usize) -> Option<Source> {
        let source = self.sources.get(at)?.clone();
        self.at = at;
        self.playing_in_it = true;
        Some(source)
    }

    /// Play `source` from now on, as it's in it: where it first is.
    /// Whether it's in it.
    pub fn go_to(&mut self, source: &Source) -> bool {
        match self.sources.iter().position(|s| s == source) {
            Some(at) => {
                self.at = at;
                self.playing_in_it = true;
                true
            }
            None => false,
        }
    }

    /// Move the ones at `from`, in their order, together to `to`, where
    /// the first of them is once moved; the one playing stays the one
    /// playing, and one taken out of it plays on between those it was
    /// between. Whether there are some, all in it, with room for them all
    /// from `to`.
    pub fn move_to(&mut self, from: &[usize], to: usize) -> bool {
        let moved = in_order(from);
        let count = self.sources.len();
        if moved.is_empty() || moved.iter().any(|&at| at >= count) || to + moved.len() > count {
            return false;
        }
        let rest = (0..count).filter(|at| moved.binary_search(at).is_err());
        let rest: Vec<usize> = rest.collect();
        let order: Vec<usize> = (rest[..to].iter().chain(&moved).chain(&rest[to..]))
            .copied()
            .collect();
        if self.playing_in_it {
            self.at = order.iter().position(|&at| at == self.at).expect("in it");
        } else {
            // Taken out, the one playing stays between the same two: those
            // put where the next was go after it.
            let before = self.at - moved.iter().filter(|&&at| at < self.at).count();
            self.at = before + if to < before { moved.len() } else { 0 };
        }
        let mut sources: Vec<Option<Source>> = std::mem::take(&mut self.sources)
            .into_iter()
            .map(Some)
            .collect();
        self.sources = (order.into_iter())
            .map(|at| sources[at].take().expect("each once"))
            .collect();
        true
    }

    /// Put `sources` in it at `at`, after the rest past its end: after one
    /// playing out of it, where they go next.
    pub fn insert(&mut self, at: usize, sources: Vec<Source>) {
        let at = at.min(self.sources.len());
        let added = sources.len();
        self.sources.splice(at..at, sources);
        if at < self.at || (at == self.at && self.playing_in_it) {
            self.at += added;
        }
    }

    /// Take the ones at `at` out of it: the one playing plays on, out of
    /// it, where it was. Whether there are some, all in it.
    pub fn remove(&mut self, at: &[usize]) -> bool {
        let removed = in_order(at);
        if removed.is_empty() || removed.iter().any(|&at| at >= self.sources.len()) {
            return false;
        }
        for &at in removed.iter().rev() {
            self.sources.remove(at);
            if at == self.at && self.playing_in_it {
                self.playing_in_it = false;
            } else if at < self.at {
                self.at -= 1;
            }
        }
        true
    }

    /// Where the one playing is, as its block's header says: "2 of 5";
    /// one taken out of it, "after 2 of 5", or "before 1 of 5".
    pub fn counter(&self) -> String {
        let count = self.sources.len();
        match self.place() {
            Place::In(at) => format!("{} of {count}", at + 1),
            Place::After(0) => format!("before 1 of {count}"),
            Place::After(before) => format!("after {before} of {count}"),
        }
    }
}

/// `places` in order, each once.
fn in_order(places: &[usize]) -> Vec<usize> {
    let mut places = places.to_vec();
    places.sort_unstable();
    places.dedup();
    places
}

#[cfg(test)]
#[path = "tests/playlist.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/playlist_properties.rs"]
mod properties;
