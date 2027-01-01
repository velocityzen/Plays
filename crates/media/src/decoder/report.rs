//! What the decoder threads of a player find out about its media.

use subtitles::Cue;

use super::{MediaInfo, Partway};
use crate::cover::Shown;
use crate::picture::Offered;
use crate::tracks::{Track, TrackKind};

/// What a decoder thread found out, for the player to take in as it ticks
/// (`Contents::hear`).
pub(crate) enum Report {
    /// What tells its file apart from others, to share frames with the other
    /// players of it (`frame_cache::file_key`): nothing does a stream.
    File(Option<String>),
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
    /// Cues were decoded, of the subtitles that play as of pick number
    /// `pick`.
    Cues { cues: Vec<Cue>, pick: u64 },
    /// Other subtitles play from now on, or none: the cues before this go.
    CuesOver,
    /// The media was looked through for its own cover: it has this one, or
    /// none.
    Cover(Option<Shown>),
    /// The cover sent for it is here, or can't be had.
    SentCover(Option<Shown>),
    /// The pictures converted from now on are of this kind.
    Offered(Offered),
    /// The frames kept for it were let go of, as its decoder rested long.
    KeptGone,
}
