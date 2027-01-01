//! What a player knows of its media: what the file holds, its cover, and the
//! subtitles around the playhead.
//!
//! The decoder threads send a [`Report`] of each thing that they find out, and
//! the player takes it in on the UI thread (`Contents::hear`).
//!
//! Each pick of a track has a number. The decode thread says what plays with
//! the number of the pick that it did last. If the user picked again
//! meanwhile, the report is late, and the later pick still shows.

use std::sync::Arc;
use std::sync::mpsc::Receiver;

use gpui::RenderImage;
use subtitles::{CueQueue, CueTiming, Showing};

use super::audio::AudioSource;
use super::cover::{Cover, Shown};
use super::decoder::{MediaInfo, Partway, Report};
use super::loudness::Measured;
use super::picture::Offered;
use super::tracks::{Track, TrackKind};

/// What is known once the media is open.
struct Known {
    /// Shared rather than copied, as the UI reads it every frame; changed
    /// (rarely) by copying it.
    info: Arc<MediaInfo>,
    /// Where the stream asks to start, till the player goes there.
    partway: Option<Partway>,
}

/// What a player knows of its media.
pub(crate) struct Contents {
    reports: Receiver<Report>,
    /// Its sound, told how loud its track is.
    audio: Option<Arc<AudioSource>>,
    /// What its file holds, once it's open.
    known: Option<Known>,
    /// How many tracks of each kind (`slot`) have been picked: the last
    /// pick's number.
    picks: [u64; 3],
    /// The subtitles it opens with are picked.
    subtitles_settled: bool,
    cues: CueQueue,
    /// The number of the first pick of subtitles whose cues show: those
    /// decoded for the picks before it are over, however late they come.
    cues_from: u64,
    /// What they show, as of the last look (`show`).
    showing: Showing,
    /// Its cover art, of its tags or a file beside it, or sent.
    cover: Cover,
    /// What kind the pictures converted last are.
    offered: Offered,
    /// The frames kept for it are gone, and nobody was told yet.
    kept_gone: bool,
    file: File,
}

/// What tells its file apart, to share frames with the other players of it.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) enum File {
    /// Not read yet: the disk may take a while.
    #[default]
    Unread,
    /// Read, and its player has yet to join them: nothing tells a stream apart.
    Read(Option<String>),
    Joined,
}

impl File {
    fn take(&mut self) -> Option<Option<String>> {
        let Self::Read(file) = self else {
            return None;
        };
        let file = file.take();
        *self = Self::Joined;
        Some(file)
    }
}

impl Contents {
    /// For a player whose decoder threads send `reports`, and whose sound is
    /// `audio`: nothing is known yet.
    pub(crate) fn new(reports: Receiver<Report>, audio: Option<Arc<AudioSource>>) -> Self {
        Self {
            reports,
            audio,
            known: None,
            picks: [0; 3],
            subtitles_settled: false,
            cues: CueQueue::default(),
            cues_from: 0,
            showing: Showing::default(),
            cover: Cover::default(),
            offered: Offered::default(),
            kept_gone: false,
            file: File::default(),
        }
    }

    /// Take in what the decoder threads found out since, with the playhead at
    /// `now`: whether that was anything.
    pub(crate) fn hear(&mut self, now: f64) -> bool {
        let mut heard = false;
        while let Ok(report) = self.reports.try_recv() {
            self.take(report, now);
            heard = true;
        }
        heard
    }

    fn take(&mut self, report: Report, now: f64) {
        match report {
            Report::File(file) => self.file = File::Read(file),
            Report::Opened(info, partway) => {
                self.tell_loudness(&info);
                self.known = Some(Known {
                    info: Arc::from(info),
                    partway,
                });
            }
            Report::Changed(change) => {
                self.change(change);
            }
            Report::Found(tracks) => self.add_tracks(&tracks),
            // Said of an earlier pick, it would hide the later, and a pick of
            // what it said would then go unsent.
            Report::Played { kind, index, pick } => {
                if self.pick_number(kind) == pick {
                    self.change(|info| info.select(kind, index));
                }
            }
            Report::PlayedSubtitles { index, alone, pick } => {
                if self.pick_number(TrackKind::Subtitle) == pick {
                    self.change(|info| {
                        info.subtitle_track = index;
                        info.forced_subtitles = alone && index.is_some();
                    });
                }
            }
            Report::SubtitlesSettled => self.subtitles_settled = true,
            Report::Cues { cues, pick } => {
                if pick >= self.cues_from {
                    self.cues.queue(now, cues);
                }
            }
            Report::CuesOver => self.cues.clear(),
            Report::Cover(own) => self.cover.found(own),
            Report::SentCover(sent) => self.cover.came(sent),
            Report::Offered(offered) => self.offered = offered,
            Report::KeptGone => self.kept_gone = true,
        }
    }

    /// Change what the file holds, on a copy, as anyone may be reading it: new
    /// info only if it changed, which is said. Said again as it was, by a
    /// decoder opened again or by what plays, it stays the info it was, so
    /// whoever holds that, as a block does to tell the menus, finds no change.
    /// Nothing until it is known.
    fn change(&mut self, change: impl FnOnce(&mut MediaInfo)) -> bool {
        let Some(known) = &self.known else {
            return false;
        };
        let mut changed = MediaInfo::clone(&known.info);
        change(&mut changed);
        if changed == *known.info {
            return false;
        }
        self.tell_loudness(&changed);
        if let Some(known) = &mut self.known {
            known.info = Arc::new(changed);
        }
        true
    }

    /// Have the sound know how loud it is, as `info` says.
    fn tell_loudness(&self, info: &MediaInfo) {
        if let Some(audio) = &self.audio {
            audio.set_loudness(info.loudness());
        }
    }

    /// What kind the pictures converted last are: SDR till one is.
    pub(crate) fn offered(&self) -> Offered {
        self.offered
    }

    /// Whether the frames kept for it were let go of since this was last
    /// asked.
    pub(crate) fn take_kept_gone(&mut self) -> bool {
        std::mem::take(&mut self.kept_gone)
    }

    /// What tells its file apart.
    pub(crate) fn file(&self) -> &File {
        &self.file
    }

    /// What tells its file apart, if that's read and its player has yet to join
    /// the others of it, as it does now.
    pub(crate) fn join_file(&mut self) -> Option<Option<String>> {
        self.file.take()
    }

    /// What its file holds, once it's open.
    pub(crate) fn info(&self) -> Option<&Arc<MediaInfo>> {
        self.known.as_ref().map(|known| &known.info)
    }

    /// Whether the media is open, and the player is where the stream asks to
    /// start.
    pub(crate) fn is_known(&self) -> bool {
        (self.known.as_ref()).is_some_and(|known| known.partway.is_none())
    }

    /// Where the stream asks to start, for the player to go there: once.
    pub(crate) fn take_partway(&mut self) -> Option<Partway> {
        self.known.as_mut()?.partway.take()
    }

    /// Whether the subtitles it opens with are picked. That can take a while,
    /// as the subtitle files beside the video are found first.
    pub(crate) fn subtitles_settled(&self) -> bool {
        self.subtitles_settled
    }

    /// The number of the last pick for `kind`, or 0 if there was none.
    pub(crate) fn pick_number(&self, kind: TrackKind) -> u64 {
        self.picks[slot(kind)]
    }

    /// The number of a new pick for `kind`.
    fn pick(&mut self, kind: TrackKind) -> u64 {
        let picks = &mut self.picks[slot(kind)];
        *picks += 1;
        *picks
    }

    /// Have track `index` play for `kind`: the pick's number, for the decode
    /// thread (`Command::Select`). None if the media isn't open yet, or that
    /// track plays already. But until the subtitles it opens with are picked,
    /// each choice of subtitles is a new pick: those may show yet.
    pub(crate) fn select_track(&mut self, kind: TrackKind, index: Option<usize>) -> Option<u64> {
        let selected = self.info()?.selected(kind);
        let settling = kind == TrackKind::Subtitle && !self.subtitles_settled;
        if selected == index && !settling {
            return None;
        }
        self.change(|info| info.select(kind, index));
        let pick = self.pick(kind);
        // Others show once they're decoded, in place of these.
        if kind == TrackKind::Subtitle && index.is_none() {
            self.show_from(pick);
        }
        Some(pick)
    }

    /// Show none of the cues there are, and only those of pick number `pick`
    /// and later ones.
    fn show_from(&mut self, pick: u64) {
        self.cues.clear();
        self.cues_from = pick;
    }

    /// Have the subtitles playing show their forced events `alone`, or all of
    /// them: the pick's number, for the decode thread (`Command::Forced`).
    /// None if that changes nothing, or no subtitles play.
    pub(crate) fn select_forced(&mut self, alone: bool) -> Option<u64> {
        self.info()?.subtitle_track?;
        if !self.change(|info| info.forced_subtitles = alone) {
            return None;
        }
        let pick = self.pick(TrackKind::Subtitle);
        // Those showing may not be forced; forced ones still show whole.
        if alone {
            self.show_from(pick);
        }
        Some(pick)
    }

    /// The number of a new pick of how the subtitles playing are read, for the
    /// decode thread (`Command::Whole`).
    pub(crate) fn select_whole(&mut self) -> u64 {
        self.pick(TrackKind::Subtitle)
    }

    /// When the subtitles show.
    pub(crate) fn timing(&self) -> CueTiming {
        self.cues.timing
    }

    /// Have the subtitles show at the times `timing` says.
    pub(crate) fn set_timing(&mut self, timing: CueTiming) {
        self.cues.timing = timing;
    }

    /// The playhead goes from `from` to `to`.
    pub(crate) fn seeked(&mut self, from: f64, to: f64) {
        self.cues.seeked(from, to);
    }

    /// Show none of the cues there are.
    pub(crate) fn clear_cues(&mut self) {
        self.cues.clear();
    }

    /// Look which subtitles show with the playhead at `now`.
    pub(crate) fn show(&mut self, now: f64) {
        self.showing = self.cues.showing(now);
    }

    /// The subtitles that show, as of the last look (`show`).
    pub(crate) fn showing(&self) -> Showing {
        self.showing.clone()
    }

    /// Its cover art, if there is some.
    pub(crate) fn cover(&self) -> Option<&Shown> {
        self.cover.shown()
    }

    /// Whether it's done looking for its cover art: till then, some can come.
    /// What the file holds is known first.
    pub(crate) fn cover_known(&self) -> bool {
        self.cover.is_known()
    }

    /// One is sent for where it has no cover art: whether that shows isn't
    /// known before it's here.
    pub(crate) fn expect_sent_cover(&mut self) {
        self.cover.sent();
    }

    /// Its cover art, taken, to let go of: it shows none any more.
    pub(crate) fn take_cover(&mut self) -> Option<Arc<RenderImage>> {
        Some(self.cover.take()?.image)
    }

    /// Add `tracks`, numbered, to those it has, in the order of their numbers:
    /// the decode thread numbers some too, and says so later.
    pub(crate) fn add_tracks(&mut self, tracks: &[Track]) {
        self.change(|info| {
            info.tracks.extend(tracks.iter().cloned());
            info.tracks.sort_by_key(|track| track.index);
        });
    }

    /// Give the track `measured` was measured of its loudness, unless its tags
    /// say it: whether that changes anything.
    pub(crate) fn set_measured(&mut self, measured: Measured) -> bool {
        self.change(|info| info.measured(measured))
    }
}

/// Where picks of `kind` are counted in `Contents::picks`.
fn slot(kind: TrackKind) -> usize {
    match kind {
        TrackKind::Video => 0,
        TrackKind::Audio => 1,
        TrackKind::Subtitle => 2,
    }
}

#[cfg(test)]
#[path = "tests/contents_hooks.rs"]
mod hooks;

#[cfg(test)]
#[path = "tests/contents.rs"]
mod tests;
