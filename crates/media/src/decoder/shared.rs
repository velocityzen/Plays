//! The state that the UI thread and the decoder threads of a player share.
//!
//! Each seek has a number, its serial. A new seek makes all results of earlier
//! seeks invalid, and [`Shared`] no longer returns them. A caller therefore
//! does not have to check the serial.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering, fence};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, OnceLock, Weak};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use subtitles::Cue;

use super::hooks::{Hooked, Hooks, changed};
use super::report::Report;
use super::timeshift::Recording;
use super::{MediaInfo, Partway};
use crate::audio::{AudioSource, Rung};
use crate::clock::{Clock, Time, Wake};
use crate::cover::Found;
use crate::frame_cache::{self, CACHE_BYTES, FrameCache, Place};
use crate::nudge::Nudge;
use crate::picture::{Offered, Picture};
use crate::tracks::{Track, TrackKind};

/// The seek generation it opens with, before any seek.
pub(crate) const FIRST_SERIAL: u64 = 1;

/// A decoded video frame that is ready to show.
pub struct VideoFrame {
    /// The media time of the frame, in seconds.
    pub pts: f64,
    /// The time of the frame in the time base of its stream, to find the frame
    /// again.
    pub timestamp: Option<i64>,
    /// The serial of the seek that the frame belongs to.
    pub serial: u64,
    /// The picture.
    pub picture: Picture,
    /// Whether the picture is made of the second field of its frame, which
    /// deinterlacing shows halfway to the next frame.
    pub second_field: bool,
    /// Whether this frame only fills the time until the requested frame of a
    /// scrub is ready.
    ///
    /// Such a frame is a keyframe far before the requested one, or a frame of
    /// an earlier scrub. It shows only if it is nearer to the requested
    /// position than the frame on the screen.
    pub lead: bool,
}

/// The frames decoded ahead, every one for the seek `serial`.
#[derive(Default)]
struct VideoQueue {
    frames: VecDeque<VideoFrame>,
    serial: u64,
    /// Where a skip landed (serial, time) when that isn't where it was
    /// asked to, for the clock.
    landed: Option<(u64, f64)>,
    /// What kind the pictures converted last are, as the player was told.
    offered: Offered,
}

/// Nothing happened since the decode thread last looked.
const QUIET: u8 = 0;
/// A test moved its time on: a wait looks whether it's over by it.
const MOVED: u8 = 1;
/// It rang: the wait it's in is over, or its next one.
const RUNG: u8 = 2;

/// Wakes the decode thread when what it waits for may have come: a
/// command, packets read, a seek carried out, a frame taken off its queue,
/// or its time moved on by a test. It carries the player's hooks, as each
/// ring goes through it.
///
/// Ringing it takes no lock, so the mixer may, on the thread of an output.
#[derive(Default)]
struct Doorbell {
    /// What happened since the decode thread last looked: `QUIET`, `MOVED`
    /// or `RUNG`, the last of these that did. Kept apart from the thread
    /// being unparked, as anything else it waits for, such as a channel,
    /// takes that.
    heard: AtomicU8,
    /// The decode thread, from its first wait on.
    waiter: OnceLock<Thread>,
    hooks: Hooked,
}

impl Wake for Doorbell {
    /// Its time moved on, which doesn't ring it: a wait looks whether it's
    /// over by it, as it is by the system's clock.
    fn wake(&self) {
        self.tell(MOVED);
    }
}

impl Rung for Doorbell {
    fn ring(&self) {
        self.hooks.ringing();
        self.tell(RUNG);
    }
}

impl Doorbell {
    /// Have the decode thread look, now or as it next waits, as `what`
    /// happened.
    fn tell(&self, what: u8) {
        // Never a plain store: over an earlier ring's, the thread might not
        // see what that one was rung for.
        self.heard.fetch_max(what, Ordering::Release);
        // With the one in `wait`: this finds the thread there, or the
        // thread, waiting for the first time, finds what it's told.
        fence(Ordering::SeqCst);
        if let Some(waiter) = self.waiter.get() {
            waiter.unpark();
        }
    }

    /// Until it rings, or `most` of `time` passes, if it's said. A ring
    /// while nobody waited ends the next wait at once. Only the decode
    /// thread waits.
    fn wait(&self, most: Option<Duration>, time: &Time) {
        let until = most.and_then(|most| time.now().checked_add(most));
        // Over by the system's clock too, though a test's time stands
        // still: an output can take the sound meanwhile. As long from its
        // start however often it's woken: each test that moves its time on
        // wakes the decoders of them all.
        let over = most.and_then(|most| Instant::now().checked_add(most));
        self.hooks.waiting(most);
        let waiter = self.waiter.get_or_init(thread::current);
        debug_assert_eq!(waiter.id(), thread::current().id(), "one thread waits");
        fence(Ordering::SeqCst);
        // Its first look is at the time too.
        let mut heard = self.look().max(MOVED);
        while heard != RUNG {
            // Unparked for something else, it sleeps on.
            if heard == MOVED {
                if until.is_some_and(|until| time.now() >= until) {
                    break;
                }
                self.hooks.sleeping(over);
            }
            match over.map(|over| over.saturating_duration_since(Instant::now())) {
                Some(left) if left.is_zero() => break,
                Some(left) => thread::park_timeout(left),
                None => thread::park(),
            }
            heard = self.look();
        }
        self.hooks.waited();
    }

    /// What happened since it last looked, which is `QUIET` from here on.
    fn look(&self) -> u8 {
        self.heard.swap(QUIET, Ordering::Acquire)
    }
}

/// The state that the UI thread and the decoder threads of one player share.
pub struct Shared {
    clock: Arc<Clock>,
    /// The seek generation the UI wants; frames and samples from older
    /// generations are ignored.
    serial: Arc<AtomicU64>,
    /// Takes what its decoder threads find out, for the player.
    reports: Sender<Report>,
    /// Why it can't play, as the thread that failed first said.
    error: OnceLock<String>,
    video: Mutex<VideoQueue>,
    audio: Option<Arc<AudioSource>>,
    /// Set to the current serial once every frame and sample for it has been queued.
    eof_serial: AtomicU64,
    /// Each set to the serial its stream has nothing more for: all of it
    /// queued, or none of it for as far as the demuxer reads ahead. One
    /// stream may end, or stop for a long while, well before the other.
    video_ended: AtomicU64,
    audio_ended: AtomicU64,
    /// Seconds of packets read ahead (`f64` bits), infinite once the demuxer
    /// reached the end. Network streams wait for some before playing.
    read_ahead: AtomicU64,
    /// Set when the player goes away; aborts network reads that are blocking.
    stop: AtomicBool,
    /// Set while a seek waits for the demux thread: a read waiting on the
    /// network, as a live stream's does for its next segment, gives up.
    seek_waits: AtomicBool,
    /// The decode thread waits for the picture's next packet to be read.
    picture_waits: AtomicBool,
    /// Rung for the decode thread: by the player when it sends a command
    /// or takes a frame, by the demux thread when it reads, and by a
    /// stepped time as it steps.
    wake: Arc<Doorbell>,
    /// The index the next track found or added takes: after the file's
    /// streams and the subtitle files beside it, once it's open.
    next_track: AtomicUsize,
    /// Where frames decoded while paused are kept, to show again without
    /// decoding: the cache of its file, once its decode thread joins it.
    place: Arc<Place>,
    /// Where the media starts on its streams' timeline (`f64` bits), NaN
    /// till that's known: what's taken off every frame's time.
    start_offset: AtomicU64,
    /// The recording of a live stream, if it's recorded.
    recording: OnceLock<Recording>,
    /// How long a refresh of the screen its frames are drawn for lasts, in
    /// seconds (`f64` bits), NaN till that's known.
    refresh_length: AtomicU64,
    /// What it nudges its app's windows by as its decoder threads find
    /// something out, to have the player take it in.
    nudge: Nudge,
}

impl frame_cache::Bell for Shared {
    fn ring(&self) {
        self.wake.ring();
    }
}

impl Shared {
    /// Creates the state of a player that has not decoded anything yet.
    ///
    /// `sample_rate` is the rate of the mixer in Hz, or `None` if there is no
    /// mixer to play the sound. `volume` is from 0 to 1.
    pub fn new(sample_rate: Option<u32>, volume: f32) -> Self {
        Self::on(sample_rate, volume, Time::System)
    }

    /// Creates the state in the same way as [`new`](Self::new), but the clock
    /// and the decoder read the time from `time`.
    pub fn on(sample_rate: Option<u32>, volume: f32, time: Time) -> Self {
        let cache = Arc::new(FrameCache::new(CACHE_BYTES));
        Self::caching(
            sample_rate,
            volume,
            time,
            Arc::new(Place::of_its_own(cache)),
        )
    }

    /// Creates the state in the same way as [`on`](Self::on), but keeps frames
    /// in the cache that `place` joins.
    ///
    /// This is the cache of the file, which other players can share. The
    /// decode thread joins it when it starts.
    pub fn caching(sample_rate: Option<u32>, volume: f32, time: Time, place: Arc<Place>) -> Self {
        let wake = Arc::new(Doorbell::default());
        let waiting: Arc<dyn Wake> = wake.clone();
        time.register_wake(Arc::downgrade(&waiting));
        let clock = Arc::new(Clock::on(time));
        let serial = Arc::new(AtomicU64::new(FIRST_SERIAL));
        // The mixer checks what it plays against the serial itself, so the
        // sound has this same one.
        let audio = sample_rate.map(|rate| {
            let source = AudioSource::new(clock.clone(), serial.clone(), rate, volume);
            Arc::new(source.ringing(wake.clone()))
        });
        Self {
            clock,
            serial,
            // To none, till it's told whom to.
            reports: mpsc::channel().0,
            error: OnceLock::new(),
            video: Mutex::new(VideoQueue::default()),
            audio,
            eof_serial: AtomicU64::new(0),
            video_ended: AtomicU64::new(0),
            audio_ended: AtomicU64::new(0),
            read_ahead: AtomicU64::new(0.0f64.to_bits()),
            stop: AtomicBool::new(false),
            seek_waits: AtomicBool::new(false),
            picture_waits: AtomicBool::new(false),
            wake,
            next_track: AtomicUsize::new(0),
            place,
            start_offset: AtomicU64::new(f64::NAN.to_bits()),
            recording: OnceLock::new(),
            refresh_length: AtomicU64::new(f64::NAN.to_bits()),
            nudge: Nudge::default(),
        }
    }

    /// Sets the signal that is sent when a decoder thread finds something out
    /// about the media.
    pub fn nudging(self, nudge: Nudge) -> Self {
        Self { nudge, ..self }
    }

    /// Have what the decoder threads find out go to `reports`.
    pub(crate) fn reporting(self, reports: Sender<Report>) -> Self {
        Self { reports, ..self }
    }

    /// Have the player take `report` in: its windows are nudged, as paused or
    /// hidden, it doesn't tick by itself.
    fn report(&self, report: Report) {
        // Nobody plays it, as a preview's.
        let _ = self.reports.send(report);
        self.nudge.nudge();
        changed();
    }

    /// Have the player know that a picture of the kind `offered` is
    /// converted: told only as it changes.
    pub(crate) fn offer(&self, offered: Offered) {
        let mut queue = self.video.lock();
        if queue.offered == offered {
            return;
        }
        queue.offered = offered;
        // Told under the lock: two threads convert, and the kind told last
        // is the one it goes by.
        let _ = self.reports.send(Report::Offered(offered));
        drop(queue);
        self.nudge.nudge();
        changed();
    }

    /// Let go of the frames kept for the player, as it rests long. It's
    /// told without a nudge: as it ticks, it has them kept again.
    pub(crate) fn let_go_of_kept(&self) {
        if self.place.close() {
            let _ = self.reports.send(Report::KeptGone);
        }
    }

    /// Records how long a refresh of the screen lasts, in seconds. Only macOS
    /// draws by refresh.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn set_refresh_length(&self, seconds: f64) {
        self.refresh_length
            .store(seconds.to_bits(), Ordering::Relaxed);
    }

    /// Returns how long a refresh of the screen lasts, in seconds, or `None`
    /// until it is known.
    pub fn refresh_length(&self) -> Option<f64> {
        Some(f64::from_bits(self.refresh_length.load(Ordering::Relaxed))).filter(|t| !t.is_nan())
    }

    /// When the last frame queued shows, if one is.
    pub(crate) fn queued_until(&self) -> Option<f64> {
        let queue = self.video.lock();
        queue.frames.back().map(|frame| frame.pts)
    }

    /// Returns the frame cache, or `None` before the decode thread joins it
    /// and after the player is gone.
    pub fn cache(&self) -> Option<Arc<FrameCache>> {
        self.place.cache()
    }

    /// Returns the place of the player in the frame cache of its file.
    pub fn place(&self) -> &Arc<Place> {
        &self.place
    }

    /// Returns the number of the player in its frame cache.
    pub fn taker(&self) -> u64 {
        self.place.taker()
    }

    /// Where the media starts on its streams' timeline, once known: what's
    /// taken off every frame's time.
    pub(crate) fn start_offset(&self) -> Option<f64> {
        Some(f64::from_bits(self.start_offset.load(Ordering::Relaxed))).filter(|t| !t.is_nan())
    }

    /// The recording that is made of a live stream, or `None` if none is.
    pub(crate) fn recording(&self) -> Option<&Recording> {
        self.recording.get()
    }

    /// The stream is recorded in `recording` from now on.
    pub(super) fn is_recorded_in(&self, recording: Recording) {
        self.recording.get_or_init(|| recording);
    }

    pub(super) fn set_start_offset(&self, offset: Option<f64>) {
        let bits = offset.unwrap_or(f64::NAN).to_bits();
        self.start_offset.store(bits, Ordering::Relaxed);
    }

    /// Returns the playback clock.
    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    /// Returns the time that the player and its decoder use.
    pub fn time(&self) -> &Time {
        self.clock.time()
    }

    /// Returns the serial of the latest seek.
    pub fn serial(&self) -> u64 {
        self.serial.load(Ordering::Acquire)
    }

    /// Starts a new seek and returns its serial.
    ///
    /// Results of earlier seeks are not returned after this.
    pub fn new_serial(&self) -> u64 {
        self.serial.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// The media is open: say what it holds, and where the stream asks to
    /// start, if that's not at its beginning.
    pub(crate) fn opened(&self, info: MediaInfo, partway: Option<Partway>) {
        self.report(Report::Opened(Box::new(info), partway));
    }

    /// Say what the file holds changes so.
    pub(crate) fn update_info(&self, change: impl FnOnce(&mut MediaInfo) + Send + 'static) {
        self.report(Report::Changed(Box::new(change)));
    }

    /// Number tracks from `next` on, as it opens.
    pub(super) fn number_tracks_from(&self, next: usize) {
        self.next_track.store(next, Ordering::Relaxed);
    }

    /// The index of a track found or added, the next free.
    pub(crate) fn number_track(&self) -> usize {
        self.next_track.fetch_add(1, Ordering::Relaxed)
    }

    /// Say `tracks`, numbered, were found beside its own.
    pub(crate) fn found_tracks(&self, tracks: Vec<Track>) {
        self.report(Report::Found(tracks));
    }

    /// Say it's done looking for the cover art of its file: `cover` is the one
    /// found, if any.
    pub(crate) fn found_cover(&self, cover: Option<Found>) {
        self.report(Report::Cover(cover.map(Found::shown)));
    }

    /// Say the cover sent for it is here, or, with none, that it can't be had.
    pub(crate) fn sent_cover_came(&self, cover: Option<Found>) {
        self.report(Report::SentCover(cover.map(Found::shown)));
    }

    /// Say the subtitles it opens with are picked.
    pub(crate) fn settle_subtitles(&self) {
        self.report(Report::SubtitlesSettled);
    }

    /// Say `cues` were decoded, of the subtitles that play once the decode
    /// thread has done pick number `pick`.
    pub(crate) fn queue_cues(&self, cues: Vec<Cue>, pick: u64) {
        if cues.is_empty() {
            return;
        }
        // Nobody plays it, as a preview's.
        let _ = self.reports.send(Report::Cues { cues, pick });
        // Playing, it ticks by itself, and they come ahead of the playhead;
        // paused meanwhile, that nudges.
        if !self.clock.is_running() {
            self.nudge.nudge();
        }
        changed();
    }

    /// Say the cues so far are over: other subtitles play from now on, or
    /// none.
    pub(crate) fn clear_cues(&self) {
        self.report(Report::CuesOver);
    }

    /// Say track `index` plays for `kind`, as the decode thread finds once
    /// it has done pick number `pick`.
    pub(crate) fn played(&self, kind: TrackKind, index: Option<usize>, pick: u64) {
        self.report(Report::Played { kind, index, pick });
    }

    /// Say subtitle track `index` plays, its forced events `alone` or not,
    /// as the decode thread finds once it has done pick number `pick`.
    pub(crate) fn played_subtitles(&self, index: Option<usize>, alone: bool, pick: u64) {
        self.report(Report::PlayedSubtitles { index, alone, pick });
    }

    /// Returns the reason that the media cannot play, after a decoder thread
    /// failed.
    pub fn error(&self) -> Option<String> {
        self.error.get().cloned()
    }

    /// Returns `true` if a decoder thread failed.
    pub fn has_failed(&self) -> bool {
        self.error.get().is_some()
    }

    /// Say why it can't play, unless a thread that failed first has. Its
    /// windows are nudged, as for a `report`: failed, it doesn't tick by itself.
    pub(crate) fn fail(&self, why: String) {
        let _ = self.error.set(why);
        self.nudge.nudge();
        changed();
    }

    /// Start the frame and sound queues again for the seek `serial`: what
    /// was queued is let go of, once its queue is.
    pub(super) fn reset_queues(&self, serial: u64) {
        let passed = self.restart_frames(serial);
        drop(passed);
        if let Some(audio) = &self.audio {
            audio.clear(serial);
        }
    }

    /// Start the frame queue again for the seek `serial`: the frames it
    /// held, to be freed once it's let go of, as drawing waits on it and
    /// freeing pictures takes a while.
    fn restart_frames(&self, serial: u64) -> VecDeque<VideoFrame> {
        let mut video = self.video.lock();
        video.serial = serial;
        std::mem::take(&mut video.frames)
    }

    /// Start the queues again for the scrub `serial`, carrying the latest
    /// frame of the scrub before over, on this one's way
    /// (`VideoFrame::lead`): it shows till this one's does, where it's
    /// nearer. Those let go of are freed once the queue is.
    pub(super) fn carry_frames_over(&self, serial: u64) {
        let mut passed = self.restart_frames(serial);
        if let Some(frame) = passed.pop_back() {
            self.push_frame(VideoFrame {
                serial,
                lead: true,
                ..frame
            });
        }
        drop(passed);
        if let Some(audio) = &self.audio {
            audio.clear(serial);
        }
    }

    /// Carry the frames queued over to the seek `serial`, each on its way
    /// (`VideoFrame::lead`): a scrub waiting for the one under way takes
    /// its serial.
    pub(super) fn renumber_frames(&self, serial: u64) {
        let mut video = self.video.lock();
        video.serial = serial;
        for frame in &mut video.frames {
            frame.serial = serial;
            frame.lead = true;
        }
    }

    /// Queue a decoded frame, unless it is for another seek than the one
    /// the queue was last started for.
    pub(super) fn push_frame(&self, frame: VideoFrame) {
        let mut queue = self.video.lock();
        if frame.serial == queue.serial {
            queue.frames.push_back(frame);
        }
    }

    /// Whether the frame queue is the seek `serial`'s still: a frame for it
    /// is queued, not let go of.
    pub(super) fn queues_for(&self, serial: u64) -> bool {
        self.video.lock().serial == serial
    }

    /// How many frames are queued, for the decode thread to keep the queue
    /// within bounds. They are all its own: for the seek it last started
    /// the queue for.
    pub(super) fn queued_frames(&self) -> usize {
        self.video.lock().frames.len()
    }

    /// What `look` has of the frames decoded for the current seek and not
    /// taken yet; `None` while the queue is an earlier seek's still. The
    /// decode thread waits meanwhile.
    pub(crate) fn with_frames<R>(
        &self,
        look: impl FnOnce(&mut VecDeque<VideoFrame>) -> R,
    ) -> Option<R> {
        let serial = self.serial();
        let mut queue = self.video.lock();
        (queue.serial == serial).then(|| look(&mut queue.frames))
    }

    /// Returns how many frames are decoded for the current seek and were not
    /// taken yet.
    pub fn frame_count(&self) -> usize {
        self.with_frames(|frames| frames.len()).unwrap_or(0)
    }

    /// Returns the media time of the next frame for the current seek, in
    /// seconds, or `None` if no frame is ready.
    pub fn next_frame_time(&self) -> Option<f64> {
        self.with_frames(|frames| frames.front().map(|frame| frame.pts))?
    }

    /// Takes the next frame for the current seek out of the queue. Returns
    /// `None` if no frame is ready.
    pub fn take_frame(&self) -> Option<VideoFrame> {
        self.with_frames(VecDeque::pop_front)?
    }

    /// Returns the sound of the player, or `None` if there is no mixer to play
    /// it.
    pub fn audio(&self) -> Option<&Arc<AudioSource>> {
        self.audio.as_ref()
    }

    /// Returns how many seconds of sound are decoded for the current seek and
    /// were not heard yet.
    ///
    /// This does not lock the queue that the mixer reads.
    pub fn queued_audio(&self) -> f64 {
        self.audio.as_ref().map_or(0.0, |audio| {
            let (serial, seconds) = audio.queued();
            if serial == self.serial() {
                seconds
            } else {
                0.0
            }
        })
    }

    /// Returns `true` if all frames and all sound for the current seek are
    /// queued.
    pub fn eof(&self) -> bool {
        self.eof_serial.load(Ordering::Acquire) == self.serial()
    }

    /// Say every frame and sample for the seek `serial` has been queued.
    pub(super) fn set_eof(&self, serial: u64) {
        self.hooks().all_queued();
        self.eof_serial.store(serial, Ordering::Release);
    }

    /// Returns `true` if no more frames come for the current seek for now.
    ///
    /// All frames are then queued, or there are none in the part that the
    /// demux thread reads ahead.
    pub fn video_ended(&self) -> bool {
        self.video_ended.load(Ordering::Acquire) == self.serial()
    }

    /// Say every frame for the seek `serial` has been queued, or there is
    /// none for as far as the demuxer reads ahead.
    pub(super) fn set_video_ended(&self, serial: u64) {
        self.video_ended.store(serial, Ordering::Release);
    }

    /// Returns `true` if no more sound comes for the current seek for now.
    ///
    /// All sound is then queued, or there is none in the part that the demux
    /// thread reads ahead.
    pub fn audio_ended(&self) -> bool {
        self.audio_ended.load(Ordering::Acquire) == self.serial()
    }

    /// Say every sample for the seek `serial` has been queued, or there is
    /// none for as far as the demuxer reads ahead.
    pub(super) fn set_audio_ended(&self, serial: u64) {
        let was = self.audio_ended.swap(serial, Ordering::AcqRel);
        if was != serial
            && let Some(audio) = &self.audio
        {
            audio.end(serial);
        }
    }

    /// Say every sample of the file for the seek `serial` has been queued:
    /// its sound is over, and what it runs into is heard straight after.
    pub(super) fn set_audio_finished(&self, serial: u64) {
        self.hooks().sound_queued();
        self.set_audio_ended(serial);
        if let Some(audio) = &self.audio {
            audio.finish(serial);
        }
    }

    /// Returns how many seconds of packets are read ahead, or infinity if the
    /// end was reached.
    ///
    /// A network stream waits for some packets before it plays.
    pub fn read_ahead(&self) -> f64 {
        f64::from_bits(self.read_ahead.load(Ordering::Relaxed))
    }

    pub(super) fn set_read_ahead(&self, seconds: f64) {
        self.read_ahead.store(seconds.to_bits(), Ordering::Relaxed);
    }

    /// Tells the decoder threads to stop, and ends network reads that block.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub(super) fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// Whether a read waiting on the network should give up: the player
    /// went away, or a seek waits.
    pub(super) fn interrupted(&self) -> bool {
        if self.stopped() {
            self.hooks().stop_interrupts();
            return true;
        }
        let seek_waits = self.seek_waits.load(Ordering::Relaxed);
        if seek_waits {
            self.hooks().seek_interrupts();
        }
        seek_waits
    }

    /// Whether a read that couldn't go on, once given up, should give up:
    /// only as the player went away. A seek waits for it.
    pub(super) fn abandoned(&self) -> bool {
        if self.seek_waits.load(Ordering::Relaxed) {
            self.hooks().seek_waits_for_read();
        }
        self.stopped()
    }

    /// Note a seek waiting for the demux thread, or taken.
    pub(super) fn set_seek_waits(&self, waits: bool) {
        self.seek_waits.store(waits, Ordering::Relaxed);
    }

    /// Returns the media time where the current seek landed, if a skip landed
    /// on another position than requested.
    ///
    /// The position is returned only once. The player moves its clock to it.
    pub fn take_landed(&self) -> Option<f64> {
        let serial = self.serial();
        let landed = self.video.lock().landed.take();
        landed
            .filter(|(landed, _)| *landed == serial)
            .map(|(_, time)| time)
    }

    /// Say the seek `serial`, a skip, landed at `time` rather than where it
    /// was asked to.
    pub(super) fn set_landed(&self, serial: u64, time: f64) {
        self.video.lock().landed = Some((serial, time));
    }

    /// Wakes the decode thread.
    ///
    /// The player calls this after it sends a command or takes a frame. The
    /// demux thread calls it after it reads packets.
    pub fn ring(&self) {
        self.wake.ring();
    }

    /// Whether it plays: its clock runs, or its sound does, run into by the
    /// player before it, its own yet to be played.
    pub(super) fn plays(&self) -> bool {
        self.clock.is_running() || (self.audio.as_ref()).is_some_and(|audio| audio.is_playing())
    }

    /// Say whether the decode thread waits for its picture's next packet
    /// to be read, its queue of them empty.
    pub(super) fn set_picture_waits(&self, waits: bool) {
        self.picture_waits.store(waits, Ordering::Relaxed);
    }

    /// Returns `true` if the decode thread waits for the next video packet.
    ///
    /// If playback stops in this state, the disk or the network is too slow,
    /// not the decoder.
    pub fn picture_waits(&self) -> bool {
        self.picture_waits.load(Ordering::Relaxed)
    }

    /// What wakes its decode thread as the player it follows decodes on,
    /// plays or not, or goes.
    pub(super) fn bell(self: &Arc<Self>) -> Weak<dyn frame_cache::Bell> {
        let weak: Weak<Self> = Arc::downgrade(self);
        weak
    }

    /// Wait, on the decode thread, until it is rung or `most` passes, if
    /// it's said. A ring while it wasn't waiting ends the next wait at
    /// once.
    pub(super) fn wait(&self, most: Option<Duration>) {
        self.wake.wait(most, self.time());
    }

    /// What a test steers and counts in its decoding: nothing, but in a
    /// test.
    pub(super) fn hooks(&self) -> &Hooked {
        &self.wake.hooks
    }
}

#[cfg(any(test, feature = "testing"))]
#[path = "tests/shared_hooks.rs"]
pub(super) mod hooks;

#[cfg(test)]
#[path = "tests/shared.rs"]
mod tests;
