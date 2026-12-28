//! What is saved of a block, so that it comes back when Plays starts again
//! (`crate::app::session`).
//!
//! This is its file or stream, its playlist, its label, its volume, and
//! whether it is muted. The position, the tracks and the picture adjustments
//! of each file are saved in `crate::progress`.
//!
//! A file can end Plays, for example with a decoder that writes where it must
//! not. If such a file came back each time, Plays could not start anymore. So
//! a block trusts a file only after it was open for a while (`Trust`). If
//! Plays ends before that, the block comes back without opening the file, and
//! opens it when the user plays it.

use std::sync::Arc;

use gpui::{App, Context};
use serde::{Deserialize, Serialize};

use super::{Block, Opening};
use crate::block::around::Around;
use crate::block::playlist::{Place, Playlist};
use media::{Mixer, Source, source};

/// Why a block does not open its file.
pub(super) const HELD: &str =
    "Plays closed unexpectedly soon after it opened this. Play it to open it again.";

/// Whether the file of a block can end Plays, as far as that is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Trust {
    /// It just opened.
    New,
    /// It was known what it holds, or why it can't play, as it was saved last.
    Known,
    /// And it was open still, the time after that.
    Trusted,
    /// Plays ended before it was trusted, so it isn't opened until it's
    /// played.
    Held,
}

/// When a block is saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saving {
    /// From time to time while Plays runs.
    Running,
    /// When Plays quits.
    Quitting,
}

/// A block as it is saved. Files and streams are saved as the text that
/// [`Source::address`] returns.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedBlock {
    /// The label from the user, if there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    label: Option<String>,
    volume: f32,
    #[serde(default)]
    muted: bool,
    /// The file or the stream that the block plays.
    source: String,
    /// The playlist, which is empty if there is none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    playlist: Vec<String>,
    /// The index of the source in the playlist, unless it plays outside the
    /// playlist.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<usize>,
    /// Whether the source can be what ends Plays, if Plays ends now.
    #[serde(default)]
    suspect: bool,
}

impl SavedBlock {
    /// Marks the source as one that can end Plays.
    ///
    /// Save this before the block opens. If Plays then ends, the next launch
    /// does not open the source.
    pub fn suspect(&mut self) {
        self.suspect = true;
    }

    /// Returns the label from the user, if there was one.
    pub fn label(&self) -> Option<&str> {
        self.label.as_deref()
    }
}

/// `source` as it's saved: a file by its whole path, wherever Plays starts
/// from the next time.
fn address(source: &Source) -> String {
    match source {
        Source::File(file) => {
            let path = std::path::absolute(file).unwrap_or_else(|_| file.clone());
            source::address(&path)
        }
        Source::Url(_) => source.address(),
    }
}

impl Block {
    /// Returns what to save of the block.
    ///
    /// Returns `None` if another Plays casts here, because the URL of a cast
    /// does not work after the cast.
    pub fn saved(&self, saving: Saving) -> Option<SavedBlock> {
        let player = self.playback.local();
        if self.received.as_ref() == Some(player.source()) {
            return None;
        }
        let playlist = self.around.playlist();
        Some(SavedBlock {
            label: self.label.clone(),
            volume: player.volume(),
            muted: player.is_muted(),
            source: address(player.source()),
            playlist: playlist.map_or_else(Vec::new, |playlist| {
                playlist.sources().iter().map(address).collect()
            }),
            place: playlist.and_then(|playlist| match playlist.place() {
                Place::In(at) => Some(at),
                Place::Out => None,
            }),
            suspect: match saving {
                Saving::Running => self.trust != Trust::Trusted,
                // It did not end Plays, unless it wasn't opened.
                Saving::Quitting => self.is_held(),
            },
        })
    }

    /// Tells the block that it was saved, which happens from time to time.
    ///
    /// The block trusts its file after the file was known at one time, and was
    /// still open at the next one.
    pub fn note_saved(&mut self) {
        let player = self.playback.local();
        let known = player.is_known() || player.error().is_some();
        self.trust = match self.trust {
            Trust::New if known => Trust::Known,
            Trust::Known => Trust::Trusted,
            trust => trust,
        };
    }

    /// Creates the block that was saved as `saved`, paused.
    ///
    /// The file does not open if it can be what ended Plays. The label is not
    /// set, because another block can have it by now.
    pub fn bring_back(saved: &SavedBlock, mixer: Option<Arc<Mixer>>, cx: &App) -> Self {
        let source = Source::addressed(&saved.source);
        let playlist = saved.playlist.iter().map(|at| Source::addressed(at));
        let playlist = Playlist::around(&source, playlist.collect(), saved.place);
        let trust = match saved.suspect {
            true => Trust::Held,
            false => Trust::New,
        };
        let around = Around::with(Some(playlist));
        let mut block = Self::with(source, around, false, trust, mixer, cx);
        block.set_volume(saved.volume);
        block.set_muted(saved.muted);
        block
    }

    /// Returns `true` if the block did not open its file, because Plays ended
    /// while it opened the file before.
    ///
    /// The block opens the file when it is played.
    pub fn is_held(&self) -> bool {
        self.trust == Trust::Held
    }

    /// It's played, so its file is to open now.
    pub(super) fn opens_held(&self) -> bool {
        self.is_held() && self.playback.local().failed_playing()
    }

    /// Open its file, if it's `opens_held`.
    pub(super) fn open_held(&mut self, cx: &mut Context<Self>) {
        if self.opens_held() {
            let source = self.playback.local().source().clone();
            self.reopen_as(source, Opening::Playing, None, cx);
        }
    }
}

#[cfg(test)]
#[path = "tests/saved.rs"]
mod tests;
