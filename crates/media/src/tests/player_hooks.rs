//! What a test asks of a player: how its decoder rests, wakes, slows and
//! picks, what it has queued and kept, and whether its previews look in
//! its frame cache first.

use std::cell::RefCell;
use std::time::Duration;

use super::*;

thread_local! {
    /// What a test does once a tick on this thread next took the frames
    /// due.
    static TOOK_FRAMES: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
}

/// A test's hooks.
pub struct Hooked;

impl Hooks for Hooked {
    fn previews_from_cache() -> bool {
        crate::decoder::preview::hooks::from_cache()
    }

    fn took_frames() {
        if let Some(then) = TOOK_FRAMES.take() {
            then();
        }
    }
}

impl Player {
    /// What it shares with its decoder threads: its clock, its sound.
    #[cfg(test)]
    pub(crate) fn shared(&self) -> &Shared {
        &self.shared
    }

    /// Do `then` with what it shares with its decoder threads once a tick
    /// on this thread next took the frames due, before the tick sees
    /// whether it has what it waits for.
    #[cfg(test)]
    pub(crate) fn after_taking_frames(&self, then: impl FnOnce(&Shared) + 'static) {
        let shared = Arc::clone(&self.shared);
        TOOK_FRAMES.set(Some(Box::new(move || then(&shared))));
    }

    /// A look at the thread of its previews, if they're on.
    pub fn preview_thread(&self) -> Option<crate::decoder::preview::hooks::Watched> {
        self.preview.as_ref().map(Preview::watched)
    }

    /// Whether the GPU declined its picture or failed on it since it
    /// opened (`test_skipped::gpu_refused`).
    pub fn refused(&self) -> bool {
        self.shared.refused()
    }

    /// Rest after `after` paused, the frames kept going after resting
    /// `pictures`. Waking takes no time, however long decoding took: a player
    /// that plays by an app's time measures that by the system's clock, and
    /// on a busy machine it would find waking slow and never rest.
    pub fn rest_after(&self, after: Duration, pictures: Duration) {
        self.shared.rest_after(after, pictures);
        self.shared.wake_in(Duration::ZERO);
    }

    /// Have decoding each of its picture's packets take `each` at least.
    pub fn slow_decoding(&self, each: Duration) {
        self.shared.slow_decoding(each);
    }

    /// Whether each of its threads that a test slowed waits for its time
    /// to move on (`Shared::taking`).
    pub fn taking(&self) -> bool {
        self.shared.taking()
    }

    /// Whether its decoder rests.
    pub fn is_resting(&self) -> bool {
        self.shared.is_resting()
    }

    /// How many times the decode thread has waited, for something to do,
    /// for a seek to land or for packets to be read.
    #[cfg(test)]
    pub(crate) fn decoder_waits(&self) -> u64 {
        self.shared.waits()
    }

    /// How many times the decode thread has waited for something to do,
    /// with no work under way in its demux threads.
    #[cfg(test)]
    pub(crate) fn decoder_idle_waits(&self) -> u64 {
        self.shared.idle_waits()
    }

    /// Whether its decoder has queued what's due now, or it failed: the
    /// frame to show, and more sound than it hears in the `next` of its
    /// time, up to half a second of it; or the end of either; or, both
    /// ended as it plays, its word that all of it is queued. And whether it's
    /// done looking for the files beside its file. For a test, to move its
    /// time on only once it has, however long the machine takes.
    pub fn has_what_is_due(&self, next: std::time::Duration) -> bool {
        if self.error().is_some() {
            return true;
        }
        // A thread a test slowed takes its time: it has all it can till
        // its time moves on.
        if self.shared.taking() {
            return true;
        }
        // Its server, a test's, holds the rest back: it has all it can
        // until it's let go on, and runs dry, as a stream does.
        if let Source::Url(url) = &self.source
            && crate::testing::holds_back(url)
        {
            return true;
        }
        // Its search for the files beside its file, real work, is done, or
        // a test holds it: its time moved on meanwhile, it would pick its
        // subtitles without them.
        if !self.shared.looked_for_files() {
            return false;
        }
        // Open, its player takes that in as its window ticks, by its time.
        let Some(info) = self.info() else {
            return self.shared.is_open();
        };
        let shared = &self.shared;
        // All of it is queued: what's left plays out.
        if shared.eof() {
            return true;
        }
        let picture_ended = !info.has_video || shared.video_ended();
        let sound_ended = !info.has_audio || shared.audio().is_none() || shared.audio_ended();
        // Both ended, all of it is read: while either has nothing queued,
        // the demuxer reads on. The decoder says all of it is queued at
        // the end of the round it ended the last in, and the player plays
        // out by that. Nothing else is due till then: its time moved on
        // meanwhile, it would play on past its end. Paused, its time
        // doesn't move it, and a decoder resting doesn't say it.
        if picture_ended && sound_ended && self.is_playing() {
            return false;
        }
        // Frames queued for the seek before it are none of its.
        let queued_until = (shared.frames()).and_then(|frames| frames.back().map(|f| f.pts));
        let video =
            picture_ended || queued_until.is_some_and(|until| until >= shared.clock().now());
        // More than plays in it, at its speed. Its time moved on to hear
        // all of it, its end not said, it would play out straight after,
        // or a step later, as soon as its decoder said so.
        let heard = (next.as_secs_f64() * shared.clock().pace().max(1.0)).min(0.5);
        // A stream buffering plays on by more than that (`done_waiting`).
        // Its time moved on meanwhile, it would buffer for as long as its
        // decoder takes.
        let plays_on = match self.network && self.phase.is_waiting() {
            true => STREAM_START_AUDIO_SECONDS,
            false => 0.0,
        };
        let queued = shared.queued_audio();
        let audio = sound_ended || (queued > heard && queued >= plays_on);
        video && audio
    }

    /// Once its decoder has looked again at all it has to do, or failed:
    /// for a test that changed what it goes by, such as the time.
    pub fn decoder_looked_again(&self) {
        let looked = self.shared.ring_to_look_again();
        crate::testing::until(|| looked() || self.error().is_some());
    }

    /// Hold the `nth` read of its file after its next seek, counted from
    /// 1, at `gate`, as a slow disk holds it.
    pub fn hold_reading(&self, nth: usize, gate: Arc<crate::testing::Gate>) {
        self.shared.hold_reading(nth, gate);
    }

    /// Have picking the subtitles it opens with take `by` at least, once
    /// it's found they aren't chosen.
    #[cfg(test)]
    pub(crate) fn slow_picking(&self, by: Duration) {
        self.shared.slow_picking(by);
    }

    /// How many of its pictures were made apart from where their frames
    /// decoded.
    #[cfg(test)]
    pub(crate) fn made_apart(&self) -> usize {
        self.shared.made_apart()
    }

    /// Give the file `chapters` in place of its own, once it's known, as
    /// none in `ignore/` over a minute long has an intro or credits.
    pub fn set_chapters(&self, chapters: Vec<crate::chapters::Chapter>) {
        self.shared.set_chapters(chapters);
    }

    /// What gives the file `chapters` in place of its own, as `set_chapters`
    /// does, whenever it's called.
    pub fn setting_chapters(
        &self,
        chapters: Vec<crate::chapters::Chapter>,
    ) -> impl FnOnce() + use<> {
        let shared = self.shared.clone();
        move || shared.set_chapters(chapters)
    }

    /// What fails the player for the reason `why`, as a decoder thread does,
    /// whenever it's called.
    pub fn failing(&self, why: &str) -> impl FnOnce() + use<> {
        let (shared, why) = (self.shared.clone(), why.to_owned());
        move || shared.fail(why)
    }

    /// Have it shown as video with alpha, once its info's known.
    #[cfg(target_os = "macos")]
    pub fn set_alpha(&self) {
        self.shared.set_alpha();
    }

    /// The times of the frames decoded for the last seek and not yet shown.
    #[cfg(test)]
    pub(crate) fn queued(&self) -> Vec<f64> {
        let Some(frames) = self.shared.frames() else {
            return Vec::new();
        };
        frames.iter().map(|frame| frame.pts).collect()
    }

    /// Whether the decode thread has got to the last seek, starting its
    /// queue.
    #[cfg(test)]
    pub(crate) fn seek_started(&self) -> bool {
        self.shared.frames().is_some()
    }

    /// Whether the sound is heard elsewhere.
    pub fn is_sound_elsewhere(&self) -> bool {
        self.shared
            .audio()
            .is_some_and(|audio| audio.elsewhere.load(Ordering::Relaxed))
    }

    /// Whether, paused where its file ends within the frames its decoder
    /// queues, it has kept all it keeps there, for a test: its decoder has
    /// queued every frame to the end, each kept as it's queued, and its
    /// prefetching has done all there is around its playhead now. Neither
    /// keeps another till it seeks or plays.
    #[cfg(debug_assertions)]
    pub fn kept_all_to_the_end(&self) -> bool {
        let around = self.around();
        self.shared.eof()
            && around.is_some()
            && (self.kept.prefetch.as_ref())
                .is_some_and(|prefetch| prefetch.wanted() == around && prefetch.is_idle())
    }
}

/// What benchmarks ask of a player.
#[cfg(target_os = "macos")]
impl Player {
    /// Whether it filled its frame cache around where it's paused, as
    /// far as it fills it.
    pub fn prefetched(&self) -> bool {
        (self.kept.prefetch.as_ref())
            .is_some_and(|prefetch| prefetch.wanted().is_some() && prefetch.is_idle())
    }

    /// How many frames it showed following another player of its file.
    pub fn followed(&self) -> u64 {
        self.shared.followed()
    }

    /// Whether its frame cache keeps the frame at `time` of its video.
    pub fn caches(&self, time: f64) -> bool {
        let pick = self.contents.pick_number(TrackKind::Video);
        let colors = self.decoding.tone.colors();
        (self.shared.cache()).is_some_and(|cache| cache.peek(pick, colors, time).is_some())
    }
}
