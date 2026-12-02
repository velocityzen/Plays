//! A block's notes on what a shortcut did: a line of text, or the reel of
//! tracks rolling to the one picked, as its view shows them for a moment
//! (`osd_view`).

use std::time::Instant;

use gpui::{Context, SharedString};

use super::block::Block;
use super::tracks::TrackChoice;

/// The note over a block on what a shortcut did.
pub(super) enum Osd {
    Text(SharedString),
    /// A track picked with a shortcut.
    Reel(TrackReel),
}

/// The tracks of a kind on a reel, like a slot machine's: the one picked
/// in the middle, the ones before and after it faded above and below.
pub(super) struct TrackReel {
    /// In the order shortcuts go through them.
    pub(super) choices: Vec<TrackChoice>,
    /// The one picked.
    pub(super) at: usize,
}

impl Block {
    /// Show a note on what's wrong, or why a shortcut did nothing: these
    /// show with notes hidden too.
    pub fn note(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.osd = Some((Osd::Text(text.into()), Instant::now()));
        cx.notify();
    }

    /// Show a note on what a shortcut changed, like the volume, unless the
    /// block has notes hidden.
    pub fn note_change(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        if self.over_video().notes {
            self.note(text, cx);
        } else {
            cx.notify();
        }
    }

    /// Roll the reel to the track a shortcut picked, unless the block has
    /// the track switcher hidden.
    pub(super) fn roll_reel(&mut self, reel: TrackReel, cx: &mut Context<Self>) {
        if self.over_video().track_switcher {
            self.osd = Some((Osd::Reel(reel), Instant::now()));
        }
        cx.notify();
    }

    /// The note showing, if it's a line of text.
    #[cfg(test)]
    pub fn noted(&self) -> Option<String> {
        match &self.osd {
            Some((Osd::Text(text), _)) => Some(text.to_string()),
            _ => None,
        }
    }

    /// Whether the reel of tracks shows.
    #[cfg(test)]
    pub fn reels(&self) -> bool {
        matches!(self.osd, Some((Osd::Reel(_), _)))
    }
}
