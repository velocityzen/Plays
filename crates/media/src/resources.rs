//! What the players of one app share.

use std::sync::Arc;

use decoders::pool::{Admission, Policy, Pool};
use subtitles::FontLoader;

use crate::frame_cache::{Files, Sharing};

/// The rules of the pool of decoders.
///
/// - Decoders are kept for a while and used again, because a new decoder takes
///   5 to 25 ms longer to start.
/// - Decoders are closed on a separate thread, because this blocks the thread
///   for 2 to 14 ms.
/// - Background work gets less of the hardware while playback needs more, so
///   that playback does not drop frames.
pub const POLICY: Policy = Policy {
    admission: Admission::Adaptive,
    ..Policy::POOLED
};

/// What the players of one app share: the hardware that decodes video, the
/// memory for decoded frames, and what draws their subtitles.
///
/// Create one value for the whole app, and give a clone of it to each player.
/// Clones share the same values. Two separate values know nothing of each
/// other, so together they can use too much of the hardware and the memory.
#[derive(Clone)]
pub struct Resources {
    /// The decoders of all players.
    pub decoders: Arc<Pool>,
    /// The caches of decoded frames, one for each open file.
    pub files: Arc<Files>,
    /// Where the players load the fonts that ASS and SSA subtitles bring: what
    /// draws the subtitles, for example the text system of gpui. With `None`,
    /// the text shows in other fonts.
    pub fonts: Option<Arc<dyn FontLoader>>,
}

impl Resources {
    /// Creates a pool of decoders with the [`POLICY`] and an empty set of
    /// caches. There is nothing that loads fonts yet.
    pub fn new() -> Self {
        Self {
            decoders: Pool::new(POLICY),
            files: Arc::new(Files::new(Sharing::SHARED)),
            fonts: None,
        }
    }
}

impl Default for Resources {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
#[path = "tests/resources.rs"]
mod tests;
