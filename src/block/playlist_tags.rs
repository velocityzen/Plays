//! The tags of the files in a playlist window.
//!
//! The tags are read in the background, one file after another, when the rows
//! of the files show. They are kept until the window closes. The tags of a
//! stream are known only after it plays, because they come over the network.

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
    /// Returns the tags of `source`. They are empty if they are not known.
    pub fn of(&self, source: &Source) -> Tags {
        self.known.get(source).cloned().unwrap_or_default()
    }

    /// Stores the tags of `source`.
    pub fn note(&mut self, source: Source, tags: Tags) {
        self.known.insert(source, tags);
    }

    /// Replaces the list of files to read with those of `sources` whose tags
    /// are not known.
    ///
    /// Returns `true` if the caller must start to read them, with
    /// [`next`](Self::next). Returns `false` if there is nothing to read, or
    /// if reading is already in progress.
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

    /// Returns the next file to read. Returns `None` if there is nothing left
    /// to read, and reading then ends.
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
