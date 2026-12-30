//! What the decoder threads of a player find out about its media.

use super::{MediaInfo, Partway};
use crate::tracks::{Track, TrackKind};

/// What a decoder thread found out, for the player to take in as it ticks
/// (`Contents::hear`).
pub(crate) enum Report {
    /// The media is open: what it holds, and where the stream asks to
    /// start, if that's not at its beginning.
    Opened(Box<MediaInfo>, Option<Partway>),
    /// What it holds changed so.
    Changed(Box<dyn FnOnce(&mut MediaInfo) + Send>),
    /// Tracks were found in the files beside it, numbered.
    Found(Vec<Track>),
    /// Track `index` plays for `kind`, as of pick number `pick`.
    Played {
        kind: TrackKind,
        index: Option<usize>,
        pick: u64,
    },
    /// Subtitle track `index` plays, its forced events `alone` or not, as
    /// of pick number `pick`.
    PlayedSubtitles {
        index: Option<usize>,
        alone: bool,
        pick: u64,
    },
    /// The subtitles it opens with are picked.
    SubtitlesSettled,
}
