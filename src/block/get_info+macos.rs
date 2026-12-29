//! The details of files for the Get Info window of Finder: of MP4, MOV, M4V, 3GP
//! and MPG files, which macOS reads itself.
//!
//! If the setting is on, a block writes the details of each of these files into
//! the file (the crate `finder-details`). It waits until the file is open, so
//! that the file does not open later because of it. A file that cannot be
//! changed plays as usual.

use finder_details::Stored;
use gpui::{AppContext as _, Context};

use super::Block;
use crate::settings::Settings;
use media::Source;

impl Block {
    /// Writes the details of the file that plays, once each time it opens, if
    /// Settings say so.
    pub(super) fn follow_get_info(&mut self, cx: &mut Context<Self>) {
        let opening = Some(self.openings());
        if self.details_stored == opening
            || !cx.global::<Settings>().get_info_details
            || !self.playback.local().is_known()
        {
            return;
        }
        self.details_stored = opening;
        let Source::File(path) = self.playback.local().source() else {
            return;
        };
        if !finder_details::can_store(path) {
            return;
        }
        let path = path.clone();
        cx.background_spawn(async move {
            match finder_details::store(&path) {
                Ok(Stored::Changed) => log::info!("{}: wrote its details", path.display()),
                Ok(Stored::Unchanged) => {}
                Err(err) => log::warn!("{}: can't write its details: {err:#}", path.display()),
            }
        })
        .detach();
    }
}

#[cfg(test)]
#[path = "tests/get_info+macos.rs"]
mod tests;
