//! What the files in a playlist's window say in their tags: read in the
//! background as their rows show, one after another, and kept till the
//! window closes. A stream's are known only once it plays, as they come
//! over the network.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use media::{Source, Tags};

#[derive(Default)]
pub(super) struct RowTags {
    /// What each says, as far as it's known: nothing, for one that can't
    /// be read.
    known: HashMap<Source, Tags>,
    /// The files to read, the next first.
    wanted: Vec<PathBuf>,
    /// Whether one is read now, to go on to those.
    reading: bool,
}

impl RowTags {
    /// What `source` says: nothing, while that's not known.
    pub fn of(&self, source: &Source) -> Tags {
        self.known.get(source).cloned().unwrap_or_default()
    }

    /// `source` says `tags`.
    pub fn note(&mut self, source: Source, tags: Tags) {
        self.known.insert(source, tags);
    }

    /// Read those of `sources`, in order, that aren't known, in place of
    /// those wanted before. Whether to start reading them (`next`).
    pub fn want<'a>(&mut self, sources: impl Iterator<Item = &'a Source>) -> bool {
        self.wanted = sources
            .filter(|source| !self.known.contains_key(source))
            .filter_map(|source| match source {
                Source::File(path) => Some(path.clone()),
                Source::Url(_) => None,
            })
            .collect();
        !self.wanted.is_empty() && !std::mem::replace(&mut self.reading, true)
    }

    /// The file to read next; none once all that's wanted is known, and
    /// reading ends.
    pub fn next(&mut self) -> Option<PathBuf> {
        let next = (self.wanted.iter())
            .position(|path| !self.known.contains_key(&Source::File(path.clone())))
            .map(|at| self.wanted.drain(..=at).next_back().expect("one"));
        self.reading = next.is_some();
        next
    }
}

/// What the file at `path` says: nothing, for one that can't be read, as
/// it won't play either.
///
/// Reads the disk, so not for the UI thread.
pub(super) fn read(path: &Path) -> Tags {
    Tags::read(path)
        .inspect_err(|err| log::info!("{err:#}"))
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "tests/playlist_tags.rs"]
mod tests;
