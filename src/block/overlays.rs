//! What shows over a block's video: the panels it shows, as Settings start
//! it, and the note on what a shortcut did (`osd`). Only these methods
//! change them: a note on a change shows only while notes show, a reel
//! only while the switcher shows, and a note goes once it has shown as
//! long as it lasts, or as another file opens.

use std::time::Instant;

use gpui::SharedString;

use super::block::osd::{Osd, Reel};
use crate::settings::OverVideo;

pub(in crate::block) struct Overlays {
    /// The panels it shows over its video.
    panels: OverVideo,
    /// The note on what a shortcut did, and when it was shown.
    note: Option<(Osd, Instant)>,
}

impl Overlays {
    /// Showing `panels`, and no note.
    pub(in crate::block) fn new(panels: OverVideo) -> Self {
        Self { panels, note: None }
    }

    /// The panels it shows over its video.
    pub(in crate::block) fn panels(&self) -> OverVideo {
        self.panels
    }

    /// Show the panels `shown` has, and hide the others.
    pub(in crate::block) fn show_panels(&mut self, shown: OverVideo) {
        self.panels = shown;
    }

    /// Show `text` from `now`, a note on what's wrong, or why a shortcut
    /// did nothing: with notes hidden too.
    pub(in crate::block) fn note(&mut self, text: SharedString, now: Instant) {
        self.note = Some((Osd::Text(text), now));
    }

    /// Show `text` from `now`, a note on what a shortcut changed, like the
    /// volume, while notes show. Whether it shows.
    pub(in crate::block) fn note_change(&mut self, text: SharedString, now: Instant) -> bool {
        let shows = self.panels.notes;
        if shows {
            self.note(text, now);
        }
        shows
    }

    /// Show `reel` from `now`, rolling to what a shortcut picked, while the
    /// switcher shows. Whether it shows.
    pub(in crate::block) fn roll(&mut self, reel: Reel, now: Instant) -> bool {
        let shows = self.panels.track_switcher;
        if shows {
            self.note = Some((Osd::Reel(reel), now));
        }
        shows
    }

    /// Let go of the note once it has shown as long as it lasts, by `now`.
    pub(in crate::block) fn let_go_of_shown(&mut self, now: Instant) {
        if (self.note.as_ref())
            .is_some_and(|(note, shown)| now.saturating_duration_since(*shown) > note.lasts())
        {
            self.note = None;
        }
    }

    /// Another file opened: the note on what a shortcut did to the one
    /// before goes.
    pub(in crate::block) fn opened(&mut self) {
        self.note = None;
    }

    /// The note or reel showing, and when it was shown.
    pub(in crate::block) fn showing(&self) -> Option<(&Osd, Instant)> {
        self.note.as_ref().map(|(note, shown)| (note, *shown))
    }
}

#[cfg(test)]
#[path = "tests/overlays.rs"]
mod tests;
