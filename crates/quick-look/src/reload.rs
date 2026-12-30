//! What a preview takes over if Quick Look loads its file again.
//!
//! Finder loads a preview again when the file changes, also if only an attribute
//! of it does, as just after the user opened it. Quick Look then prepares a
//! second preview of the file while the first one still shows. It closes the
//! first one, and shows the second one. The second one continues where the first
//! one stopped.
//!
//! If the user closes the panel and opens it again, Quick Look closes the first
//! preview before it prepares the second one. The file then starts again.

use crate::menus::Pick;

/// Where a preview was when it closed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stop {
    /// The position in seconds.
    pub position: f64,
    pub is_playing: bool,
    /// The tracks and the speed.
    pub picks: Vec<Pick>,
}

/// How a preview starts when it shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Start {
    /// At the beginning of the file.
    #[default]
    New,
    /// Where the preview before it stopped.
    From(Stop),
}

impl Start {
    /// Returns `true` if the preview plays when it shows. `by_itself` says
    /// whether a new preview plays there.
    pub fn plays(&self, by_itself: bool) -> bool {
        match self {
            Self::New => by_itself,
            Self::From(stop) => stop.is_playing,
        }
    }
}

#[cfg(test)]
#[path = "tests/reload.rs"]
mod tests;
