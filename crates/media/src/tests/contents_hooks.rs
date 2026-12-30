//! What a test asks of what a player knows of its media.

use std::sync::mpsc;

use super::*;
use crate::decoder::Shared;

impl Contents {
    /// `shared`, and what its player knows of its media.
    pub(crate) fn of(shared: Shared) -> (Shared, Self) {
        let (reports, heard) = mpsc::channel();
        let shared = shared.reporting(reports);
        let contents = Self::new(heard, shared.audio().cloned());
        (shared, contents)
    }

    /// What its file holds, with all the decoder threads found out till now.
    pub(crate) fn info_now(&mut self) -> Arc<MediaInfo> {
        self.hear(0.0);
        self.info().expect("its file is open").clone()
    }
}
