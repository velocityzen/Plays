//! The playlist of a block: the files that play one after another, and which
//! of them plays.
//!
//! A playlist comes from files that open together, if Settings → Playback say
//! so, or from the playlist window. A file that is removed while it plays
//! continues to play. After it ends, the playlist starts from its first file.

use media::Source;

/// The files that a block plays one after another, and the place of the
/// current one.
#[derive(Clone, PartialEq)]
pub struct Playlist {
    sources: Vec<Source>,
    place: Place,
}

/// The place of the current file in a playlist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The file is in the playlist at this index, which starts at 0.
    In(usize),
    /// The file was removed from the playlist while it played.
    Out,
}

impl Playlist {
    /// Creates a playlist that plays `sources` from the first one.
    ///
    /// Returns `None` if there are fewer than two sources.
    pub fn new(sources: Vec<Source>) -> Option<Self> {
        (sources.len() > 1).then(|| Self::playing(sources, 0))
    }

    /// Creates a playlist of `sources`, where the one at index `at` plays now.
    ///
    /// `at` must be a valid index.
    pub fn playing(sources: Vec<Source>, at: usize) -> Self {
        debug_assert!(at < sources.len(), "the one playing is in it");
        Self {
            sources,
            place: Place::In(at),
        }
    }

    /// Creates a playlist of `sources` while `source` plays.
    ///
    /// `at` is the index of `source`. If `source` is not there, it plays
    /// outside the playlist.
    pub fn around(source: &Source, sources: Vec<Source>, at: Option<usize>) -> Self {
        let at = at.filter(|&at| sources.get(at) == Some(source));
        Self {
            sources,
            place: at.map_or(Place::Out, Place::In),
        }
    }

    /// Returns the files and streams of the playlist, in order.
    pub fn sources(&self) -> &[Source] {
        &self.sources
    }

    /// Returns the place of the current file.
    pub fn place(&self) -> Place {
        self.place
    }

    /// Returns `true` if the playlist is empty, or lists only the file that
    /// plays now.
    pub fn is_redundant(&self) -> bool {
        self.sources.is_empty() || (self.sources.len() == 1 && self.place != Place::Out)
    }

    /// Returns the source before (`-1`) or after (`1`) the current one, or
    /// `None` if there is none.
    ///
    /// If the current file was removed from the playlist, the first source
    /// comes after it, and none comes before it.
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

    /// Moves to the source before (`-1`) or after (`1`) the current one, and
    /// returns it.
    ///
    /// Returns `None` if there is no such source. The playlist then does not
    /// change.
    pub fn step(&mut self, direction: i32) -> Option<Source> {
        self.play(self.beside_at(direction)?)
    }

    /// Moves to the source at index `at`, and returns it.
    ///
    /// Returns `None` if there is no such source. The playlist then does not
    /// change.
    pub fn play(&mut self, at: usize) -> Option<Source> {
        let source = self.sources.get(at)?.clone();
        self.place = Place::In(at);
        Some(source)
    }

    /// Moves to the first entry that is `source`. Returns `false` if the
    /// playlist does not contain it.
    pub fn go_to(&mut self, source: &Source) -> bool {
        match self.sources.iter().position(|s| s == source) {
            Some(at) => {
                self.place = Place::In(at);
                true
            }
            None => false,
        }
    }

    /// Moves the entries at the indexes `from` together to index `to`.
    ///
    /// The entries keep their order, and the first of them is at `to`
    /// afterward. The current file stays the current file. Returns `false`,
    /// and changes nothing, if `from` is empty, if an index is not valid, or
    /// if there is not enough room after `to`.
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

    /// Inserts `sources` at index `at`, or at the end if `at` is past the end.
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

    /// Removes the entries at the indexes `at`.
    ///
    /// If the current file is one of them, it continues to play outside the
    /// playlist. Returns `false`, and changes nothing, if `at` is empty or if
    /// an index is not valid.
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

    /// Returns the place of the current file as the header shows it, such as
    /// "2 of 5".
    ///
    /// If the current file was removed from the playlist, the text is like
    /// "before 1 of 5".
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
