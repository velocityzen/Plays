//! What a player's UI thread and its decoder threads share. Each seek
//! starts a generation, numbered by a serial; what was decoded or found
//! for an earlier one is never handed out once the next has started, so
//! nothing that takes from here has to check the serial itself.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use gpui::RenderImage;
use parking_lot::{Condvar, MappedMutexGuard, Mutex, MutexGuard};
use subtitles::CueQueue;

use super::MediaInfo;
use crate::media::audio::AudioSource;
#[cfg(test)]
use crate::media::clock::Wake;
use crate::media::clock::{Clock, Time};
use crate::media::frame_cache::{self, CACHE_BYTES, FrameCache, Place};
use crate::media::picture::Picture;
use crate::media::tracks::{Track, TrackKind};
#[cfg(test)]
use crate::testing::Gate;

pub struct VideoFrame {
    pub pts: f64,
    /// When it shows in its stream's own time base, to find it again.
    pub timestamp: Option<i64>,
    pub serial: u64,
    pub picture: Picture,
    /// A scrub's keyframe, far before where it goes, shown while the frame
    /// there decodes where it's nearer that than the frame shown.
    pub lead: bool,
}

/// The frames decoded ahead, every one for the seek `serial`.
#[derive(Default)]
struct VideoQueue {
    frames: VecDeque<VideoFrame>,
    serial: u64,
}

/// How long a paused player's decoder has had nothing to do before it
/// rests (`Shared::rests_now`).
const REST_AFTER: Duration = Duration::from_secs(3);

/// How long it rests before the frames kept, to seek onto at once, go
/// too (`Shared::rested_long`).
const PICTURES_REST_AFTER: Duration = Duration::from_secs(60);

/// Whether a paused player's decode thread rests, its video decoder, the
/// frames it queued and the packets read for it let go of till its next
/// seek; and what keeps it from resting.
struct Rest {
    resting: bool,
    /// The player wanted it awake, to play or step on, since the decode
    /// thread last looked.
    stirred: bool,
    /// It never rests: its block casts.
    awake: bool,
    /// How long it has nothing to do, paused, before it rests; and how
    /// long it rests before the frames kept go.
    after: Duration,
    pictures_after: Duration,
    /// How long waking it may take, at most, for tests.
    wake_most: Duration,
}

/// The decode thread's doorbell, shared in a test with its time, which
/// rings it as the test moves it on.
#[cfg(test)]
type Bell = Arc<Doorbell>;

/// The decode thread's doorbell.
#[cfg(not(test))]
type Bell = Doorbell;

/// Wakes the decode thread when what it waits for may have come: a
/// command, packets read, a seek carried out, a frame taken off its queue.
#[derive(Default)]
struct Doorbell {
    rung: Mutex<bool>,
    bell: Condvar,
    /// How many times the decode thread waited, for tests to tell it
    /// sleeps.
    #[cfg(test)]
    waits: AtomicU64,
    /// How many of those waits have ended.
    #[cfg(test)]
    ended: AtomicU64,
    /// What a test opens the next time it rings.
    #[cfg(test)]
    opens: Mutex<Option<Arc<Gate>>>,
}

#[cfg(test)]
impl Wake for Doorbell {
    fn wake(&self) {
        self.ring();
    }
}

impl Doorbell {
    fn ring(&self) {
        #[cfg(test)]
        if let Some(gate) = self.opens.lock().take() {
            gate.open();
        }
        *self.rung.lock() = true;
        self.bell.notify_one();
    }

    /// Until it rings, or `timeout` passes. A ring while nobody waited
    /// ends the next wait at once.
    fn wait(&self, timeout: Duration) {
        #[cfg(test)]
        {
            self.waits.fetch_add(1, Ordering::Relaxed);
            crate::testing::changed();
        }
        let mut rung = self.rung.lock();
        if !*rung {
            self.bell.wait_for(&mut rung, timeout);
        }
        *rung = false;
        #[cfg(test)]
        self.ended.fetch_add(1, Ordering::Relaxed);
    }

    #[cfg(test)]
    fn waits(&self) -> u64 {
        self.waits.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    fn ended(&self) -> u64 {
        self.ended.load(Ordering::Relaxed)
    }

    /// Whether it rang since this, or a wait, last looked.
    #[cfg(test)]
    fn rang(&self) -> bool {
        std::mem::take(&mut *self.rung.lock())
    }
}

/// Everything the UI thread and the decoder threads share for one player.
pub struct Shared {
    clock: Arc<Clock>,
    /// The seek generation the UI wants; frames and samples from older
    /// generations are ignored.
    serial: Arc<AtomicU64>,
    /// Shared rather than copied, as the UI reads it every frame; changed
    /// (rarely) by copying it.
    info: Mutex<Option<Arc<MediaInfo>>>,
    error: Mutex<Option<String>>,
    video: Mutex<VideoQueue>,
    audio: Option<Arc<AudioSource>>,
    /// Embedded cover art (for example in an MP3 or M4A).
    cover: Mutex<Option<Arc<RenderImage>>>,
    /// It has looked for its cover art, found or not.
    cover_known: AtomicBool,
    /// Subtitle cues decoded ahead of the playhead.
    subtitles: Mutex<CueQueue>,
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
    /// Where a skip landed (serial, time) when that isn't where it was
    /// asked to, for the clock.
    landed: Mutex<Option<(u64, f64)>>,
    /// Rung for the decode thread: by the player when it sends a command
    /// or takes a frame, by the demux thread when it reads, and by a
    /// stepped time as it steps.
    wake: Bell,
    /// How many tracks of each kind (`pick_slot`) have been picked, the
    /// last pick's number: changed and read with `info` locked.
    picks: [AtomicU64; 3],
    /// The index the next track found or added takes: after the file's
    /// streams and the subtitle files beside it, once it's open.
    next_track: AtomicUsize,
    /// Whether the subtitles it opens with are picked: once the subtitle
    /// files beside it are found, or they've been waited for long enough.
    subtitles_settled: AtomicBool,
    /// Whether subtitles have been asked for since it opened, those
    /// showing or others, or none.
    subtitles_chosen: AtomicBool,
    /// Where frames decoded while paused are kept, to show again without
    /// decoding: the cache of its file, once its decode thread joins it.
    place: Arc<Place>,
    /// Whether the decode thread rests, paused.
    rest: Mutex<Rest>,
    /// Where the media starts on its streams' timeline (`f64` bits), NaN
    /// till that's known: what's taken off every frame's time.
    start_offset: AtomicU64,
    /// The screen refreshes its frames were drawn for lately.
    refreshes: Mutex<Refreshes>,
    /// How long decoding each of the picture's packets takes at least,
    /// for tests.
    #[cfg(test)]
    slowed: Mutex<Duration>,
    /// Till when each of its threads that takes the time a test slowed it
    /// by now takes it.
    #[cfg(test)]
    taking: Mutex<Vec<Instant>>,
    /// How many times a read waiting on the network was told to give up
    /// for a seek, for tests.
    #[cfg(test)]
    seeks_interrupting: AtomicUsize,
    /// How many times one was told to give up as the player went away,
    /// for tests: kept by a test once the player's gone.
    #[cfg(test)]
    stops_interrupting: Arc<AtomicUsize>,
    /// How making its pictures goes, for tests.
    #[cfg(test)]
    converting: Mutex<Converting>,
    /// How decoding on a second decoder goes, for tests.
    #[cfg(test)]
    twinning: Mutex<Twinning>,
    /// How long picking the subtitles it opens with takes at least, once
    /// it's found they aren't chosen, for tests.
    #[cfg(test)]
    picking: Mutex<Duration>,
    /// Where a test holds its decode thread as it says all of it is
    /// queued.
    #[cfg(test)]
    all_queued: Mutex<Option<Arc<Gate>>>,
    /// Where a test holds its decode thread in the middle of the next
    /// packet of its picture it decodes.
    #[cfg(test)]
    decoding_held: Mutex<Option<Arc<Gate>>>,
    /// How many frames it queued following another player of the file,
    /// for benchmarks.
    #[cfg(test)]
    followed: AtomicU64,
}

/// How a paused player's decoder that doesn't rest has been: busy, paused
/// with nothing to do since a time, or that long already, its frames kept
/// let go of.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Idle {
    #[default]
    Busy,
    Since(Instant),
    LetGo,
}

/// How many of the refreshes its frames were drawn for lately it knows the
/// length of.
#[cfg(any(target_os = "macos", test))]
const REFRESHES_KEPT: usize = 15;

/// How long a refresh may last, in seconds: one between two that's longer,
/// or shorter, is a gap in its frames being drawn, or two of a screen's.
#[cfg(any(target_os = "macos", test))]
const REFRESH_LENGTHS: std::ops::RangeInclusive<f64> = 0.002..=0.05;

/// The screen refreshes a player's frames were drawn for lately: when the
/// last showed, and how long each of those before it lasted.
#[derive(Default)]
struct Refreshes {
    #[cfg(any(target_os = "macos", test))]
    last: Option<Instant>,
    #[cfg(any(target_os = "macos", test))]
    lasted: VecDeque<f64>,
    /// The middle of those, worked out as they change: each frame decoded
    /// reads it.
    middle: Option<f64>,
    /// How many times that was worked out, for tests.
    #[cfg(test)]
    middles: usize,
}

/// How decoding a player's frames on a second decoder goes, for tests.
#[cfg(test)]
#[derive(Default)]
struct Twinning {
    /// Whether decoding a packet there panics.
    panics: bool,
    /// How many frames came out of it.
    decoded: usize,
}

/// How making a player's pictures goes, for tests.
#[cfg(test)]
#[derive(Default)]
struct Converting {
    /// How long making each takes at least.
    slowed: Duration,
    /// Whether converting a frame on the GPU fails.
    #[cfg(target_os = "macos")]
    fails: bool,
    /// Whether making one apart panics.
    panics: bool,
    /// How many pictures were made apart.
    made: usize,
}

impl frame_cache::Bell for Shared {
    fn ring(&self) {
        self.wake.ring();
    }
}

impl Shared {
    /// For a player that has decoded nothing yet. Its sound is resampled
    /// to `sample_rate`, when there is a mixer to play it, and plays at
    /// `volume`.
    pub fn new(sample_rate: Option<u32>, volume: f32) -> Self {
        Self::on(sample_rate, volume, Time::System)
    }

    /// As `new`, its clock and its decoder reading the time from `time`.
    pub fn on(sample_rate: Option<u32>, volume: f32, time: Time) -> Self {
        let cache = Arc::new(FrameCache::new(CACHE_BYTES));
        Self::caching(
            sample_rate,
            volume,
            time,
            Arc::new(Place::of_its_own(cache)),
        )
    }

    /// As `on`, keeping frames in the cache `place` joins: the cache of
    /// the file it plays, which other players of it may share, once its
    /// decode thread joins it.
    pub fn caching(sample_rate: Option<u32>, volume: f32, time: Time, place: Arc<Place>) -> Self {
        let wake = Bell::default();
        #[cfg(test)]
        {
            let waiting: Arc<dyn Wake> = wake.clone();
            time.wakes(Arc::downgrade(&waiting));
        }
        let clock = Arc::new(Clock::on(time));
        let serial = Arc::new(AtomicU64::new(1));
        // The mixer checks what it plays against the serial itself, so the
        // sound has this same one.
        let audio = sample_rate.map(|rate| {
            Arc::new(AudioSource::new(
                clock.clone(),
                serial.clone(),
                rate,
                volume,
            ))
        });
        Self {
            clock,
            serial,
            info: Mutex::new(None),
            error: Mutex::new(None),
            video: Mutex::new(VideoQueue::default()),
            audio,
            cover: Mutex::new(None),
            cover_known: AtomicBool::new(false),
            subtitles: Mutex::new(CueQueue::default()),
            eof_serial: AtomicU64::new(0),
            video_ended: AtomicU64::new(0),
            audio_ended: AtomicU64::new(0),
            read_ahead: AtomicU64::new(0.0f64.to_bits()),
            stop: AtomicBool::new(false),
            seek_waits: AtomicBool::new(false),
            landed: Mutex::new(None),
            wake,
            picks: Default::default(),
            next_track: AtomicUsize::new(0),
            subtitles_settled: AtomicBool::new(false),
            subtitles_chosen: AtomicBool::new(false),
            place,
            start_offset: AtomicU64::new(f64::NAN.to_bits()),
            refreshes: Mutex::default(),
            rest: Mutex::new(Rest {
                resting: false,
                stirred: false,
                awake: false,
                after: REST_AFTER,
                pictures_after: PICTURES_REST_AFTER,
                wake_most: Duration::MAX,
            }),
            #[cfg(test)]
            slowed: Mutex::new(Duration::ZERO),
            #[cfg(test)]
            taking: Mutex::new(Vec::new()),
            #[cfg(test)]
            seeks_interrupting: AtomicUsize::new(0),
            #[cfg(test)]
            stops_interrupting: Arc::default(),
            #[cfg(test)]
            converting: Mutex::default(),
            #[cfg(test)]
            twinning: Mutex::default(),
            #[cfg(test)]
            picking: Mutex::new(Duration::ZERO),
            #[cfg(test)]
            all_queued: Mutex::new(None),
            #[cfg(test)]
            decoding_held: Mutex::new(None),
            #[cfg(test)]
            followed: AtomicU64::new(0),
        }
    }

    /// Hold its decode thread at `gate` as it's to say all of it is
    /// queued, each stream ended, for tests.
    #[cfg(test)]
    pub fn hold_all_queued(&self, gate: Arc<Gate>) {
        *self.all_queued.lock() = Some(gate);
    }

    /// Hold its decode thread at `gate` in the middle of the next packet
    /// of its picture it decodes, once it has read the time that what
    /// decoding the packet takes is read from: as a busy machine holds
    /// it there, for tests.
    #[cfg(test)]
    pub fn hold_decoding(&self, gate: Arc<Gate>) {
        *self.decoding_held.lock() = Some(gate);
    }

    /// On the decode thread, in the middle of a packet: wait at the gate
    /// a test holds it at, if one does, once.
    #[cfg(test)]
    pub(super) fn held_decoding(&self) {
        let gate = self.decoding_held.lock().take();
        if let Some(gate) = gate {
            gate.pass();
        }
    }

    /// Open `gate` the next time its decode thread is rung: by a test
    /// that looks again at what it does, or moves its time on.
    #[cfg(test)]
    pub fn open_when_rung(&self, gate: Arc<Gate>) {
        *self.wake.opens.lock() = Some(gate);
    }

    /// Have decoding each of the picture's packets take `each` at least,
    /// for tests.
    #[cfg(test)]
    pub fn slow_decoding(&self, each: Duration) {
        *self.slowed.lock() = each;
    }

    /// How long decoding each of the picture's packets takes at least.
    #[cfg(test)]
    pub(super) fn slowed(&self) -> Duration {
        *self.slowed.lock()
    }

    /// Take `took` of its time, as a test slowed this thread by: the
    /// system's, or as the test moves its time on, which it can once this
    /// thread is taking it (`taking`).
    #[cfg(test)]
    pub(super) fn take(&self, took: Duration) {
        if took.is_zero() {
            return;
        }
        let until = self.time().now() + took;
        self.taking.lock().push(until);
        crate::testing::changed();
        self.time().sleep_until(until);
        let mut taking = self.taking.lock();
        if let Some(at) = taking.iter().position(|taken| *taken == until) {
            taking.swap_remove(at);
        }
        drop(taking);
        crate::testing::changed();
    }

    /// Whether a thread of its takes the time a test slowed it by now, and
    /// each that does goes on only once its time moves on: none's time
    /// has come, to wake to.
    #[cfg(test)]
    pub fn taking(&self) -> bool {
        let now = self.time().now();
        let taking = self.taking.lock();
        !taking.is_empty() && taking.iter().all(|until| *until > now)
    }

    /// How many of its threads take the time a test slowed them by now,
    /// their time come or not.
    #[cfg(test)]
    pub fn takers(&self) -> usize {
        self.taking.lock().len()
    }

    /// Have making each of its pictures take `each` at least, for tests.
    #[cfg(test)]
    pub fn slow_converting(&self, each: Duration) {
        self.converting.lock().slowed = each;
    }

    /// How long making each of its pictures takes at least.
    #[cfg(test)]
    pub(super) fn slowed_converting(&self) -> Duration {
        self.converting.lock().slowed
    }

    /// Have converting its frames on the GPU fail, for tests.
    #[cfg(all(test, target_os = "macos"))]
    pub fn fail_converting(&self) {
        self.converting.lock().fails = true;
    }

    /// Whether converting its frames on the GPU fails.
    #[cfg(all(test, target_os = "macos"))]
    pub(super) fn fails_converting(&self) -> bool {
        self.converting.lock().fails
    }

    /// Have making its pictures apart panic, for tests.
    #[cfg(test)]
    pub fn panic_converting(&self) {
        self.converting.lock().panics = true;
    }

    /// Have picking the subtitles it opens with take `by` at least, once
    /// it's found they aren't chosen, for tests.
    #[cfg(test)]
    pub fn slow_picking(&self, by: Duration) {
        *self.picking.lock() = by;
    }

    /// How long picking the subtitles it opens with takes at least.
    #[cfg(test)]
    pub(super) fn slowed_picking(&self) -> Duration {
        *self.picking.lock()
    }

    /// Whether making its pictures apart panics.
    #[cfg(test)]
    pub(super) fn panics_converting(&self) -> bool {
        self.converting.lock().panics
    }

    /// Count a picture made apart, for tests.
    #[cfg(test)]
    pub(super) fn made_apart_one(&self) {
        self.converting.lock().made += 1;
    }

    /// How many of its pictures were made apart.
    #[cfg(test)]
    pub fn made_apart(&self) -> usize {
        self.converting.lock().made
    }

    /// Have decoding a packet on its second decoder panic, for tests.
    #[cfg(all(test, target_os = "macos"))]
    pub fn panic_twin(&self) {
        self.twinning.lock().panics = true;
    }

    /// Whether decoding a packet on its second decoder panics.
    #[cfg(test)]
    pub(super) fn panics_twin(&self) -> bool {
        self.twinning.lock().panics
    }

    /// Count a frame out of its second decoder, for tests.
    #[cfg(test)]
    pub(super) fn decoded_twinned_one(&self) {
        self.twinning.lock().decoded += 1;
    }

    /// How many frames came out of its second decoder.
    #[cfg(test)]
    pub fn decoded_twinned(&self) -> usize {
        self.twinning.lock().decoded
    }

    /// Count a frame queued following another player, for benchmarks.
    #[cfg(test)]
    pub(super) fn followed_one(&self) {
        self.followed.fetch_add(1, Ordering::Relaxed);
    }

    /// How many frames it queued following another player of the file.
    #[cfg(test)]
    pub fn followed(&self) -> u64 {
        self.followed.load(Ordering::Relaxed)
    }

    /// Note that a screen refresh its frames are drawn for shows `at`: how
    /// long one lasts is known from those before. Only macOS draws by
    /// refresh, from its display link.
    #[cfg(any(target_os = "macos", test))]
    pub fn note_refresh(&self, at: Instant) {
        let mut refreshes = self.refreshes.lock();
        if let Some(last) = refreshes.last
            && let Some(lasted) = at.checked_duration_since(last)
            && REFRESH_LENGTHS.contains(&lasted.as_secs_f64())
        {
            refreshes.lasted.push_back(lasted.as_secs_f64());
            if refreshes.lasted.len() > REFRESHES_KEPT {
                refreshes.lasted.pop_front();
            }
            let mut sorted = [0.0; REFRESHES_KEPT];
            let sorted = &mut sorted[..refreshes.lasted.len()];
            for (to, &from) in sorted.iter_mut().zip(&refreshes.lasted) {
                *to = from;
            }
            sorted.sort_by(f64::total_cmp);
            refreshes.middle = sorted.get(sorted.len() / 2).copied();
            #[cfg(test)]
            {
                refreshes.middles += 1;
            }
        }
        if refreshes.last.is_none_or(|last| at > last) {
            refreshes.last = Some(at);
        }
    }

    /// How long a refresh of the screen its frames are drawn on lasts, in
    /// seconds: the middle of those it was drawn for lately; `None` till
    /// it's known.
    pub fn refresh(&self) -> Option<f64> {
        self.refreshes.lock().middle
    }

    /// How many times how long a refresh lasts was worked out, for tests.
    #[cfg(test)]
    pub fn refreshes_worked_out(&self) -> usize {
        self.refreshes.lock().middles
    }

    /// Whether the decode thread rests, its video decoder let go of till
    /// its next seek.
    pub fn is_resting(&self) -> bool {
        self.rest.lock().resting
    }

    /// Have the decode thread keep its video decoder, to play or step on
    /// from what it decodes: whether it rests, and has to be woken by a
    /// seek. One that was about to rest doesn't.
    pub fn stir(&self) -> bool {
        let mut rest = self.rest.lock();
        rest.stirred = true;
        rest.resting
    }

    /// Never rest from now on, `awake`, as while its block casts; or rest
    /// again, paused.
    pub fn stay_awake(&self, awake: bool) {
        self.rest.lock().awake = awake;
    }

    /// Rest after `after` paused with nothing to do, letting go of the
    /// frames kept after resting `pictures_after`, for tests.
    #[cfg(test)]
    pub fn rest_after(&self, after: Duration, pictures_after: Duration) {
        let mut rest = self.rest.lock();
        rest.after = after;
        rest.pictures_after = pictures_after;
    }

    /// Let waking it take `most` at most, for tests.
    #[cfg(test)]
    pub fn wake_within(&self, most: Duration) {
        self.rest.lock().wake_most = most;
    }

    /// On the decode thread, once a round, at `now`: whether it rests from
    /// now on, having had nothing to do, not `busy`, since `still`, for
    /// long enough, waking it taking `waking` and the frames queued
    /// `lasting`. Stirred meanwhile, it's busy; and it stays awake where
    /// waking takes longer than half what the frames queued last, which
    /// play while it wakes, or how long isn't known.
    pub(super) fn rests_now(
        &self,
        now: Instant,
        still: &mut Option<Instant>,
        busy: bool,
        waking: Option<Duration>,
        lasting: Duration,
    ) -> bool {
        let mut rest = self.rest.lock();
        let slow = waking.is_none_or(|waking| waking * 2 > lasting || waking > rest.wake_most);
        if std::mem::take(&mut rest.stirred) || busy || slow || rest.awake || rest.resting {
            *still = None;
            return false;
        }
        let since = *still.get_or_insert(now);
        if now.duration_since(since) < rest.after {
            return false;
        }
        *still = None;
        rest.resting = true;
        true
    }

    /// Whether it's been paused with nothing to do, `idle`, by `now` as
    /// long as resting and then the frames kept going take, where it
    /// doesn't rest, as where waking would be slow or its block casts:
    /// once, till it's busy again. `since` is how it's been.
    pub(super) fn idle_long(&self, since: &mut Idle, idle: bool, now: Instant) -> bool {
        let rest = self.rest.lock();
        if !idle || rest.resting {
            *since = Idle::Busy;
            return false;
        }
        let from = match *since {
            Idle::LetGo => return false,
            Idle::Since(from) => from,
            Idle::Busy => {
                *since = Idle::Since(now);
                now
            }
        };
        if now.saturating_duration_since(from) < rest.after.saturating_add(rest.pictures_after) {
            return false;
        }
        *since = Idle::LetGo;
        true
    }

    /// Whether it's rested long enough by `now`, since `rested`, for the
    /// frames kept to go.
    pub(super) fn rested_long(&self, rested: Instant, now: Instant) -> bool {
        now.saturating_duration_since(rested) >= self.rest.lock().pictures_after
    }

    /// On the decode thread: it's awake again, its video decoder open.
    pub(super) fn woke(&self) {
        self.rest.lock().resting = false;
    }

    /// When the last frame queued shows, if one is.
    pub(in crate::media) fn queued_until(&self) -> Option<f64> {
        let queue = self.video.lock();
        queue.frames.back().map(|frame| frame.pts)
    }

    /// The frames decoded while paused, kept to show again: none till its
    /// decode thread joins its file's cache, nor once its player's gone.
    pub fn cache(&self) -> Option<Arc<FrameCache>> {
        self.place.cache()
    }

    /// The cache its decode thread joined, for tests that look in it once
    /// it's decoded.
    #[cfg(test)]
    pub fn joined(&self) -> Arc<FrameCache> {
        self.cache().expect("its file's cache joined")
    }

    /// Its place in its file's frame cache.
    pub fn place(&self) -> &Arc<Place> {
        &self.place
    }

    /// Who it takes frames as, in its cache.
    pub fn taker(&self) -> u64 {
        self.place.taker()
    }

    /// Where the media starts on its streams' timeline, once known: what's
    /// taken off every frame's time.
    pub(in crate::media) fn start_offset(&self) -> Option<f64> {
        Some(f64::from_bits(self.start_offset.load(Ordering::Relaxed))).filter(|t| !t.is_nan())
    }

    pub(super) fn set_start_offset(&self, offset: Option<f64>) {
        let bits = offset.unwrap_or(f64::NAN).to_bits();
        self.start_offset.store(bits, Ordering::Relaxed);
    }

    /// The number of the latest pick of a track of `kind`
    /// (`select_track`): none, 0.
    pub fn pick(&self, kind: TrackKind) -> u64 {
        self.picks[pick_slot(kind)].load(Ordering::Relaxed)
    }

    /// The playback clock, which the picture follows and the sound nudges.
    pub fn clock(&self) -> &Clock {
        &self.clock
    }

    /// Where it and its decoder read the time.
    pub fn time(&self) -> &Time {
        self.clock.time()
    }

    /// The seek generation the UI wants.
    pub fn serial(&self) -> u64 {
        self.serial.load(Ordering::Acquire)
    }

    /// Start a new seek generation, and say its serial. Nothing decoded
    /// for an earlier one is handed out from now on.
    pub fn new_serial(&self) -> u64 {
        self.serial.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// What the file holds, once it is known: shared, not copied.
    pub fn info(&self) -> Option<Arc<MediaInfo>> {
        self.info.lock().clone()
    }

    pub(super) fn set_info(&self, info: MediaInfo) {
        *self.info.lock() = Some(Arc::new(info));
    }

    /// Change what the file holds (`change_info`); nothing until it is
    /// known.
    pub(super) fn update_info(&self, change: impl FnOnce(&mut MediaInfo)) {
        if let Some(info) = self.info.lock().as_mut() {
            change_info(info, change);
        }
    }

    /// Number tracks from `next` on, as it opens.
    pub(super) fn number_tracks_from(&self, next: usize) {
        self.next_track.store(next, Ordering::Relaxed);
    }

    /// The index of a track found or added, the next free.
    pub(super) fn number_track(&self) -> usize {
        self.next_track.fetch_add(1, Ordering::Relaxed)
    }

    /// Number `tracks`, other files' added to it, and say it has them,
    /// unless what the file holds isn't known yet. Whether it is.
    pub fn add_tracks(&self, tracks: &mut [Track]) -> bool {
        let mut info = self.info.lock();
        let Some(info) = info.as_mut() else {
            return false;
        };
        for track in tracks.iter_mut() {
            track.index = self.number_track();
        }
        change_info(info, |info| info.tracks.extend(tracks.iter().cloned()));
        true
    }

    /// Say track `index` plays for `kind`, unless it does already or what
    /// the file holds isn't known yet. The pick's number if it changed, to
    /// send the decode thread with (see `played`). Subtitles chosen while
    /// it picks those it opens with are a pick however they compare with
    /// what's said to show: what it picked may be said only after.
    pub fn select_track(&self, kind: TrackKind, index: Option<usize>) -> Option<u64> {
        let mut info = self.info.lock();
        let subtitles = kind == TrackKind::Subtitle && info.is_some();
        if subtitles {
            self.subtitles_chosen.store(true, Ordering::Relaxed);
        }
        let info = info.as_mut()?;
        if info.selected(kind) != index {
            change_info(info, |info| info.select(kind, index));
        } else if !subtitles || self.subtitles_settled() {
            return None;
        }
        Some(self.picks[pick_slot(kind)].fetch_add(1, Ordering::Relaxed) + 1)
    }

    /// Note the subtitles it opens with picked.
    pub(super) fn settle_subtitles(&self) {
        self.subtitles_settled.store(true, Ordering::Relaxed);
        // A test waiting for them looks again.
        #[cfg(test)]
        crate::testing::changed();
    }

    /// Whether the subtitles it opens with are picked.
    pub fn subtitles_settled(&self) -> bool {
        self.subtitles_settled.load(Ordering::Relaxed)
    }

    /// Whether subtitles, or how they show, have been picked since it
    /// opened, the ones showing among them.
    pub(super) fn subtitles_picked(&self) -> bool {
        let _info = self.info.lock();
        self.subtitles_chosen.load(Ordering::Relaxed)
            || self.picks[pick_slot(TrackKind::Subtitle)].load(Ordering::Relaxed) != 0
    }

    /// Say the subtitles playing show their forced events `alone`, or all
    /// of them, unless they do already or none play. The pick's number if
    /// it changed, to send the decode thread with (see `played_subtitles`).
    pub fn select_forced(&self, alone: bool) -> Option<u64> {
        let mut info = self.info.lock();
        let info = info
            .as_mut()
            .filter(|info| info.subtitle_track.is_some() && info.forced_subtitles != alone)?;
        change_info(info, |info| info.forced_subtitles = alone);
        let slot = pick_slot(TrackKind::Subtitle);
        Some(self.picks[slot].fetch_add(1, Ordering::Relaxed) + 1)
    }

    /// The number of a pick of how the subtitles playing are read, which
    /// changes nothing said of them, to send the decode thread with (see
    /// `played_subtitles`).
    pub fn select_whole(&self) -> u64 {
        let slot = pick_slot(TrackKind::Subtitle);
        self.picks[slot].fetch_add(1, Ordering::Relaxed) + 1
    }

    /// Say track `index` plays for `kind`, as the decode thread finds once
    /// it has done pick number `pick`, unless a later one is to come: that
    /// shows till then. Said of an earlier pick, it would hide the later,
    /// and a pick of what it said would then go unsent.
    pub(super) fn played(&self, kind: TrackKind, index: Option<usize>, pick: u64) {
        let mut info = self.info.lock();
        if self.picks[pick_slot(kind)].load(Ordering::Relaxed) != pick {
            return;
        }
        if let Some(info) = info.as_mut() {
            change_info(info, |info| info.select(kind, index));
        }
    }

    /// Say subtitle track `index` plays, its forced events `alone` or not,
    /// as the decode thread finds once it has done pick number `pick`, as
    /// `played` says a track.
    pub(super) fn played_subtitles(&self, index: Option<usize>, alone: bool, pick: u64) {
        let mut info = self.info.lock();
        if self.picks[pick_slot(TrackKind::Subtitle)].load(Ordering::Relaxed) != pick {
            return;
        }
        if let Some(info) = info.as_mut() {
            change_info(info, |info| {
                info.subtitle_track = index;
                info.forced_subtitles = alone && index.is_some();
            });
        }
    }

    /// Why it can't play, once a decoder thread has failed.
    pub fn error(&self) -> Option<String> {
        self.error.lock().clone()
    }

    /// Whether a decoder thread has failed.
    pub fn has_failed(&self) -> bool {
        self.error.lock().is_some()
    }

    /// Say why it can't play, unless a thread that failed first has.
    pub(in crate::media) fn fail(&self, why: String) {
        self.error.lock().get_or_insert(why);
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

    /// Start the queues again for the scrub `serial`, carrying the frame
    /// of the scrub before over, the latest not a keyframe on its way
    /// (`VideoFrame::lead`): it shows till this one's does. Those let go
    /// of are freed once the queue is.
    pub(super) fn carry_frames_over(&self, serial: u64) {
        let mut passed = self.restart_frames(serial);
        if let Some(at) = passed.iter().rposition(|frame| !frame.lead)
            && let Some(frame) = passed.remove(at)
        {
            self.push_frame(VideoFrame { serial, ..frame });
        }
        drop(passed);
        if let Some(audio) = &self.audio {
            audio.clear(serial);
        }
    }

    /// Carry the frames queued over to the seek `serial`: a scrub waiting
    /// for the one under way takes its serial.
    pub(super) fn renumber_frames(&self, serial: u64) {
        let mut video = self.video.lock();
        video.serial = serial;
        for frame in &mut video.frames {
            frame.serial = serial;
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

    /// The frames decoded for the current seek and not yet taken, held
    /// while taking from them. `None` while the queue is still an earlier
    /// seek's, before the decode thread has started it again.
    pub fn frames(&self) -> Option<MappedMutexGuard<'_, VecDeque<VideoFrame>>> {
        let serial = self.serial();
        MutexGuard::try_map(self.video.lock(), |queue| {
            (queue.serial == serial).then_some(&mut queue.frames)
        })
        .ok()
    }

    /// The player's sound, when there is a mixer to play it.
    pub fn audio(&self) -> Option<&Arc<AudioSource>> {
        self.audio.as_ref()
    }

    /// Seconds of sound decoded for the current seek and not yet heard,
    /// taking no lock the mixer waits on.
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

    /// Embedded cover art (for example in an MP3 or M4A).
    pub fn cover(&self) -> Option<Arc<RenderImage>> {
        self.cover.lock().clone()
    }

    /// Whether it has looked for its cover art: till then, one may come.
    pub fn cover_known(&self) -> bool {
        self.cover_known.load(Ordering::Acquire)
    }

    /// Done looking for its cover art: show `cover`, the one found, if
    /// any, unless some shows already.
    pub(super) fn found_cover(&self, cover: Option<Arc<RenderImage>>) {
        if let Some(cover) = cover {
            self.cover.lock().get_or_insert(cover);
        }
        self.cover_known.store(true, Ordering::Release);
        #[cfg(test)]
        crate::testing::changed();
    }

    /// The cover art, to let go of.
    pub fn take_cover(&self) -> Option<Arc<RenderImage>> {
        self.cover.lock().take()
    }

    /// Subtitle cues decoded ahead of the playhead, held while working on
    /// them. Seeks keep them, so they have no serial to check.
    pub fn subtitles(&self) -> MutexGuard<'_, CueQueue> {
        self.subtitles.lock()
    }

    /// Whether every frame and sample for the current seek has been queued.
    pub fn eof(&self) -> bool {
        self.eof_serial.load(Ordering::Acquire) == self.serial()
    }

    /// Say every frame and sample for the seek `serial` has been queued.
    pub(super) fn set_eof(&self, serial: u64) {
        #[cfg(test)]
        {
            let gate = self.all_queued.lock().clone();
            if let Some(gate) = gate {
                gate.pass();
            }
        }
        self.eof_serial.store(serial, Ordering::Release);
    }

    /// Whether every frame for the current seek has been queued, or there
    /// is none for as far as the demuxer reads ahead.
    pub fn video_ended(&self) -> bool {
        self.video_ended.load(Ordering::Acquire) == self.serial()
    }

    /// Say every frame for the seek `serial` has been queued, or there is
    /// none for as far as the demuxer reads ahead.
    pub(super) fn set_video_ended(&self, serial: u64) {
        self.video_ended.store(serial, Ordering::Release);
    }

    /// Whether every sample for the current seek has been queued, or there
    /// is none for as far as the demuxer reads ahead.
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
        self.set_audio_ended(serial);
        if let Some(audio) = &self.audio {
            audio.finish(serial);
        }
    }

    /// Seconds of packets read ahead, infinite once the demuxer reached
    /// the end. Network streams wait for some before playing.
    pub fn read_ahead(&self) -> f64 {
        f64::from_bits(self.read_ahead.load(Ordering::Relaxed))
    }

    pub(super) fn set_read_ahead(&self, seconds: f64) {
        self.read_ahead.store(seconds.to_bits(), Ordering::Relaxed);
    }

    /// Stop the decoder threads, as the player goes away; aborts network
    /// reads that are blocking.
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
            #[cfg(test)]
            self.stops_interrupting.fetch_add(1, Ordering::Relaxed);
            return true;
        }
        let seek_waits = self.seek_waits.load(Ordering::Relaxed);
        #[cfg(test)]
        if seek_waits {
            self.seeks_interrupting.fetch_add(1, Ordering::Relaxed);
        }
        seek_waits
    }

    /// How many times a read waiting on the network was told to give up
    /// for a seek: for tests.
    #[cfg(test)]
    pub fn seeks_interrupting(&self) -> usize {
        self.seeks_interrupting.load(Ordering::Relaxed)
    }

    /// How many times a read waiting on the network was told to give up
    /// as the player went away, when asked: for a test, which asks once
    /// the player's gone.
    #[cfg(test)]
    pub fn stops_interrupting(&self) -> impl Fn() -> usize + use<> {
        let stops = self.stops_interrupting.clone();
        move || stops.load(Ordering::Relaxed)
    }

    /// Note a seek waiting for the demux thread, or taken.
    pub(super) fn set_seek_waits(&self, waits: bool) {
        self.seek_waits.store(waits, Ordering::Relaxed);
    }

    /// Where the current seek landed, when it was a skip that landed away
    /// from where it was asked to, for the clock; once. One for an earlier
    /// seek is let go of.
    pub fn take_landed(&self) -> Option<f64> {
        let serial = self.serial();
        let landed = self.landed.lock().take();
        landed
            .filter(|(landed, _)| *landed == serial)
            .map(|(_, time)| time)
    }

    /// Say the seek `serial`, a skip, landed at `time` rather than where it
    /// was asked to.
    pub(super) fn set_landed(&self, serial: u64, time: f64) {
        *self.landed.lock() = Some((serial, time));
    }

    /// Wake the decode thread: by the player when it sends a command or
    /// takes a frame, and by the demux thread when it reads.
    pub fn ring(&self) {
        self.wake.ring();
    }

    /// What wakes its decode thread as the player it follows decodes on,
    /// plays or not, or goes.
    pub(super) fn bell(self: &Arc<Self>) -> Weak<dyn frame_cache::Bell> {
        let weak: Weak<Self> = Arc::downgrade(self);
        weak
    }

    /// Wait, on the decode thread, until it is rung or `timeout` passes. A
    /// ring while it wasn't waiting ends the next wait at once.
    pub(super) fn wait(&self, timeout: Duration) {
        self.wake.wait(timeout);
    }

    /// How many times the decode thread waited, for tests to tell it
    /// sleeps.
    #[cfg(test)]
    pub fn waits(&self) -> u64 {
        self.wake.waits()
    }

    /// Ring the decode thread to look again at all it has to do, for a
    /// test that changed what it goes by: whether it has. It has once it
    /// starts a wait after the one the ring ends, the wait it's in or, if
    /// it's looking now, its next.
    #[cfg(test)]
    pub fn ring_to_look_again(&self) -> impl Fn() -> bool + '_ {
        let ended = self.wake.ended();
        self.ring();
        move || self.wake.waits() >= ended + 2
    }

    /// Whether the decode thread was woken since this, or its wait, last
    /// looked: for tests.
    #[cfg(test)]
    pub fn rang(&self) -> bool {
        self.wake.rang()
    }

    /// Queue `frames` for the seek it's at, after those queued for it, as
    /// the decode thread does: for tests.
    #[cfg(test)]
    pub fn queue(&self, frames: impl IntoIterator<Item = VideoFrame>) {
        let serial = self.serial();
        let mut queue = self.video.lock();
        if queue.serial != serial {
            queue.serial = serial;
            queue.frames.clear();
        }
        queue.frames.extend(
            frames
                .into_iter()
                .map(|frame| VideoFrame { serial, ..frame }),
        );
    }

    /// Say the seek it's at, a skip, landed at `time`: for tests.
    #[cfg(test)]
    pub fn land(&self, time: f64) {
        self.set_landed(self.serial(), time);
    }

    /// Give the file `chapters` in place of its own, once it's known.
    #[cfg(test)]
    pub fn set_chapters(&self, chapters: Vec<crate::media::chapters::Chapter>) {
        self.update_info(|info| info.chapters = chapters);
    }

    /// Have its video shown as having alpha, once its info's known.
    #[cfg(all(test, target_os = "macos"))]
    pub fn set_alpha(&self) {
        self.update_info(|info| info.alpha = true);
    }
}

/// Change what a file holds, `info`, on a copy, as anyone may be reading
/// it: new info only if it changed. Said again as it was, by a decoder
/// opened again or by what plays, it stays the info it was, so whoever
/// holds that, as a block does to tell the menus, finds no change.
fn change_info(info: &mut Arc<MediaInfo>, change: impl FnOnce(&mut MediaInfo)) {
    let mut changed = MediaInfo::clone(info);
    change(&mut changed);
    if changed != **info {
        *info = Arc::new(changed);
    }
}

/// Where picks of `kind` are counted in `Shared::picks`.
fn pick_slot(kind: TrackKind) -> usize {
    match kind {
        TrackKind::Video => 0,
        TrackKind::Audio => 1,
        TrackKind::Subtitle => 2,
    }
}

#[cfg(test)]
#[path = "tests/shared.rs"]
mod tests;
