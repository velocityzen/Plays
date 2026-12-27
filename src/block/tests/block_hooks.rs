//! A test's hooks into a block: a tick that fails as the test says, and
//! what a test sets and reads of the block.

use std::sync::Arc;

use gpui::{Context, RenderImage};

use super::{Block, Hooks, Playlist};
use media::{Player, Source};

/// A test's hooks: what each tick panics with, if anything.
#[derive(Default)]
pub(crate) struct Hooked {
    pub panic_while_ticking: Option<&'static str>,
}

impl Hooks for Hooked {
    /// Panics with what the test set.
    fn ticking(&self) {
        if let Some(why) = self.panic_while_ticking {
            panic!("{why}");
        }
    }
}

impl Block {
    /// Its folder has been looked through, for the files before and after.
    pub fn knows_neighbors(&self) -> bool {
        self.around.knows_folder()
    }

    /// Hold `cover` as what showed of the sound file before.
    pub(in crate::block) fn hold_cover(&mut self, cover: Arc<RenderImage>) {
        self.held_cover = Some(cover);
    }

    /// Play through `playlist` as it is, at the file it's at.
    pub(in crate::block) fn set_playlist_as(&mut self, playlist: Option<Playlist>) {
        self.around.set_playlist_as(playlist);
    }

    /// Play `sources`, the first of which it plays, one after another;
    /// none for fewer than two.
    pub fn set_playlist(&mut self, sources: Vec<Source>, cx: &mut Context<Self>) {
        self.around.replace_playlist(Playlist::new(sources));
        cx.notify();
    }

    /// The file opened ahead, for its sound to run straight into: its
    /// player, and whether it's set to.
    pub fn opened_ahead(&self) -> Option<(&Source, &Player, bool)> {
        self.playback.next()
    }

    /// The file opened ahead, let go of since as it has a picture.
    pub fn let_go_ahead(&self) -> Option<&Source> {
        self.playback.released_next()
    }
}
