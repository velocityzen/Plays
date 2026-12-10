//! A block's notes on what a shortcut did: a line of text, or a reel of
//! what it goes through, tracks, speeds, shapes, upscalings or tone
//! mappings, rolling to the one picked, as its view shows them for a
//! moment (`osd_view`).

use std::time::{Duration, Instant};

use gpui::{Context, SharedString};

use super::Block;
use crate::block::tracks::TrackChoice;
use crate::ui;
use crate::ui::theme::motion::{OSD_DURATION, REEL_DURATION};

/// The note over a block on what a shortcut did.
pub(in crate::block) enum Osd {
    Text(SharedString),
    /// One of several picked with a shortcut: a track, a speed, an aspect
    /// ratio, a crop, an upscaling or a tone mapping.
    Reel(Reel),
}

impl Osd {
    /// How long it shows, fading out over the last of it: a line of text
    /// a moment, a reel longer, as it rolls.
    pub(in crate::block) fn lasts(&self) -> Duration {
        match self {
            Self::Text(_) => OSD_DURATION,
            Self::Reel(_) => REEL_DURATION,
        }
    }
}

/// What a shortcut goes through, on a reel like a slot machine's: the one
/// picked in the middle, the ones before and after it faded above and
/// below.
pub(in crate::block) struct Reel {
    /// In the order the shortcut goes through them.
    pub(in crate::block) rows: Vec<ReelRow>,
    /// The one picked.
    pub(in crate::block) at: usize,
    /// Which way it rolls to it: up a row from the one before, down a row
    /// from the one after, or not at all, picked from a menu.
    pub(in crate::block) roll: Roll,
    /// Whether it stops at its first and last rows, as speeds do, rather
    /// than going round from the last to the first.
    pub(in crate::block) ends: bool,
}

impl Reel {
    /// What a shortcut goes round, from the last to the first.
    pub(in crate::block) fn round(rows: Vec<ReelRow>, at: usize, roll: Roll) -> Self {
        Self {
            rows,
            at,
            roll,
            ends: false,
        }
    }

    /// What a shortcut goes along, stopping at either end.
    pub(in crate::block) fn ended(rows: Vec<ReelRow>, at: usize, roll: Roll) -> Self {
        Self {
            ends: true,
            ..Self::round(rows, at, roll)
        }
    }

    /// The row `offset` rows after the one picked (before it, if less than
    /// 0), going round; none past either end of a reel that has them.
    pub(in crate::block) fn row(&self, offset: isize) -> Option<&ReelRow> {
        let count = self.rows.len() as isize;
        let at = self.at as isize + offset;
        let at = if self.ends {
            at
        } else {
            at.rem_euclid(count.max(1))
        };
        usize::try_from(at).ok().and_then(|at| self.rows.get(at))
    }
}

impl ReelRow {
    /// A row with a name alone.
    pub(in crate::block) fn named(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            detail: None,
        }
    }
}

/// A row on a reel: a name, and what more there is to say of it.
pub(in crate::block) struct ReelRow {
    pub(in crate::block) label: String,
    pub(in crate::block) detail: Option<String>,
}

impl From<&TrackChoice> for ReelRow {
    fn from(choice: &TrackChoice) -> Self {
        Self {
            label: choice.label.clone(),
            detail: choice.detail.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::block) enum Roll {
    /// Up a row, from the one before.
    Forward,
    /// Down a row, from the one after.
    Back,
    Still,
}

impl Roll {
    /// To the one before (`back`), or to the one after.
    pub(in crate::block) fn going(back: bool) -> Self {
        if back { Self::Back } else { Self::Forward }
    }
}

impl Block {
    /// Show a note on what's wrong, or why a shortcut did nothing: these
    /// show with notes hidden too.
    pub fn note(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.osd = Some((Osd::Text(text.into()), ui::now(cx)));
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

    /// Roll the reel to what a shortcut picked, unless the block has the
    /// switcher hidden.
    pub(in crate::block) fn roll_reel(&mut self, reel: Reel, cx: &mut Context<Self>) {
        if self.over_video().track_switcher {
            self.osd = Some((Osd::Reel(reel), ui::now(cx)));
        }
        cx.notify();
    }

    /// Let go of the note once it's been shown as long as it lasts, by
    /// `now`.
    pub(in crate::block) fn let_go_of_shown_note(&mut self, now: Instant) {
        if self
            .osd
            .as_ref()
            .is_some_and(|(osd, shown)| now.saturating_duration_since(*shown) > osd.lasts())
        {
            self.osd = None;
        }
    }

    /// The note or reel showing, and when it was shown.
    pub(in crate::block) fn osd(&self) -> Option<(&Osd, Instant)> {
        self.osd.as_ref().map(|(osd, shown)| (osd, *shown))
    }

    /// The note showing, if it's a line of text.
    #[cfg(test)]
    pub fn noted(&self) -> Option<String> {
        match &self.osd {
            Some((Osd::Text(text), _)) => Some(text.to_string()),
            _ => None,
        }
    }

    /// Whether a reel shows.
    #[cfg(test)]
    pub fn reels(&self) -> bool {
        matches!(self.osd, Some((Osd::Reel(_), _)))
    }
}

#[cfg(test)]
#[path = "tests/osd.rs"]
mod tests;
