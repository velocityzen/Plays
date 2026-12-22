//! A block's playlist: files opened at once, played one after another in
//! it, as Settings → Playback can have them, or put together in its
//! playlist window; and which of them plays. One taken out of it while it
//! plays plays on, out of it, and the playlist goes on from its first once
//! it ends.

use media::Source;

#[derive(Clone, PartialEq)]
pub struct Playlist {
    sources: Vec<Source>,
    place: Place,
}

/// Where the one playing is in a playlist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// In it, at this place, from 0.
    In(usize),
    /// Out of it, taken out as it played.
    Out,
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
            place: Place::In(at),
        }
    }

    /// What it lists, in order.
    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    /// Where the one playing is in it.
    pub fn place(&self) -> Place {
        self.place
    }

    /// Whether it says no more than its block does alone: nothing, or the
    /// one playing alone.
    pub fn says_nothing(&self) -> bool {
        self.sources.is_empty() || (self.sources.len() == 1 && self.place != Place::Out)
    }

    /// The one before (`-1`) or after (`1`) the one playing, if there is:
    /// after one out of it, its first, and none before.
    pub fn beside(&self, direction: i32) -> Option<&Source> {
        self.sources.get(self.beside_at(direction)?)
    }

    fn beside_at(&self, direction: i32) -> Option<usize> {
        match self.place {
            Place::In(at) if direction < 0 => at.checked_sub(1),
            Place::In(at) => Some(at + 1),
            Place::Out => (direction > 0).then_some(0),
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
        self.place = Place::In(at);
        Some(source)
    }

    /// Play `source` from now on, as it's in it: where it first is.
    /// Whether it's in it.
    pub fn go_to(&mut self, source: &Source) -> bool {
        match self.sources.iter().position(|s| s == source) {
            Some(at) => {
                self.place = Place::In(at);
                true
            }
            None => false,
        }
    }

    /// Move the ones at `from`, in their order, together to `to`, where
    /// the first of them is once moved; the one playing stays the one
    /// playing. Whether there are some, all in it, with room for them all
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
        if let Place::In(playing) = &mut self.place {
            *playing = order.iter().position(|at| at == playing).expect("in it");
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

    /// Put `sources` in it at `at`, after the rest past its end.
    pub fn insert(&mut self, at: usize, sources: Vec<Source>) {
        let at = at.min(self.sources.len());
        let added = sources.len();
        self.sources.splice(at..at, sources);
        if let Place::In(playing) = &mut self.place
            && at <= *playing
        {
            *playing += added;
        }
    }

    /// Take the ones at `at` out of it: the one playing plays on, out of
    /// it. Whether there are some, all in it.
    pub fn remove(&mut self, at: &[usize]) -> bool {
        let removed = in_order(at);
        if removed.is_empty() || removed.iter().any(|&at| at >= self.sources.len()) {
            return false;
        }
        for &at in removed.iter().rev() {
            self.sources.remove(at);
            match &mut self.place {
                Place::In(playing) if at == *playing => self.place = Place::Out,
                Place::In(playing) if at < *playing => *playing -= 1,
                _ => {}
            }
        }
        true
    }

    /// Where the one playing is, as its block's header says: "2 of 5";
    /// one taken out of it, "before 1 of 5".
    pub fn counter(&self) -> String {
        let count = self.sources.len();
        match self.place() {
            Place::In(at) => format!("{} of {count}", at + 1),
            Place::Out => format!("before 1 of {count}"),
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
