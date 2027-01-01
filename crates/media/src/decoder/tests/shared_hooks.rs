//! A test's hooks into a player's decoding: what slows, holds or fails
//! it, and what it counts. And the helpers tests set its shared state up
//! with.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use decoders::Decoder;
#[cfg(target_os = "macos")]
use decoders::decoding::{Decoding, Seen};
use parking_lot::{MappedMutexGuard, Mutex, MutexGuard};

use super::{RUNG, Shared, VideoFrame};
use crate::clock::Time;
use crate::decoder::demux::{self, Demuxer, Feed};
use crate::decoder::hooks::Hooks;
use crate::decoder::rest::Limits;
use crate::frame_cache::FrameCache;
use crate::picture::Offered;
use crate::source::Source;
use crate::testing::{Gate, Work};

/// Files whose decode thread a test holds at a gate once their media is
/// known, before it reads a packet.
pub static HELD_KNOWN: std::sync::Mutex<Vec<(PathBuf, Arc<Gate>)>> =
    std::sync::Mutex::new(Vec::new());

/// Files a test holds shut at a gate (`testing::held_media`), before their
/// decode thread opens them.
pub static HELD_MEDIA: std::sync::Mutex<Vec<(PathBuf, Arc<Gate>)>> =
    std::sync::Mutex::new(Vec::new());

/// Cover files a test holds shut at a gate (`testing::held_cover`).
pub static HELD_COVERS: std::sync::Mutex<Vec<(PathBuf, Arc<Gate>)>> =
    std::sync::Mutex::new(Vec::new());

/// What a test slows, holds or fails in a player's decoding, and what
/// that counts.
#[derive(Default)]
pub(in crate::decoder) struct Hooked {
    /// Whether its media is open, and that's said.
    open: AtomicBool,
    /// How long it's paused before it rests, and so on.
    limits: Mutex<Limits>,
    /// What waking its video decoder takes, where a test says that,
    /// however long decoding took.
    waking: Mutex<Option<Duration>>,
    /// Whether its video decoder rests.
    resting: AtomicBool,
    /// How many times the decode thread waited, for tests to tell it
    /// sleeps.
    waits: AtomicU64,
    /// How many of those waits have ended.
    ended: AtomicU64,
    /// How many of those waits it started with no work under way in its
    /// demux threads: waits for something to do, not for a seek to land
    /// or packets to be read.
    idle_waits: AtomicU64,
    /// How many times it slept in its waits, or slept on.
    sleeps: AtomicU64,
    /// Till when it last slept by the system's clock, or none, till rung.
    sleeps_till: Mutex<Option<Instant>>,
    /// How long its last wait was to last at most, or none, till rung.
    most: Mutex<Option<Option<Duration>>>,
    /// What a test opens the next time the decode thread's doorbell rings.
    opens: Mutex<Option<Arc<Gate>>>,
    /// How long decoding each of the picture's packets takes at least.
    slowed: Mutex<Duration>,
    /// Till when each of its threads that takes the time a test slowed it
    /// by now takes it.
    taking: Mutex<Vec<Instant>>,
    /// How many times a read waiting on the network was told to give up
    /// for a seek.
    seeks_interrupting: AtomicUsize,
    /// How many times one went on though a seek waited for it.
    seeks_waiting: AtomicUsize,
    /// How many times one was told to give up as the player went away:
    /// kept by a test once the player's gone.
    stops_interrupting: Arc<AtomicUsize>,
    /// How making its pictures goes.
    converting: Mutex<Converting>,
    /// How decoding on a second decoder goes.
    twinning: Mutex<Twinning>,
    /// Whether the GPU declined its picture or failed on it, in its own
    /// decoder or the second.
    refused: AtomicBool,
    /// How long picking the subtitles it opens with takes at least, once
    /// it's found they aren't chosen.
    picking: Mutex<Duration>,
    /// Where a test holds its decode thread as it says all of its sound
    /// is queued.
    sound_queued: Mutex<Option<Arc<Gate>>>,
    /// Where a test holds its decode thread as it says all of it is
    /// queued.
    all_queued: Mutex<Option<Arc<Gate>>>,
    /// Where a test holds its decode thread in the middle of the next
    /// packet of its picture it decodes.
    decoding_held: Mutex<Option<Arc<Gate>>>,
    /// How many frames it queued following another player of the file,
    /// for benchmarks.
    followed: AtomicU64,
    /// How many times it looked for the cover of its file.
    covers_looked_for: AtomicUsize,
    /// Its search for the files beside its file, while there's one.
    looking: Mutex<Option<Arc<Work>>>,
    /// What its demux threads fill, while they're there.
    demuxers: Mutex<Vec<Weak<Demuxer>>>,
    /// Where a test holds the next seek one of its demux threads carries
    /// out.
    seek_held: demux::hooks::SeekHeld,
    /// Where a test holds a read one of its demux threads makes after its
    /// next seek.
    read_held: demux::hooks::ReadHeld,
}

/// A search for the files beside a file: done once it's let go of.
pub(in crate::decoder) struct Looking(Arc<Work>);

impl Drop for Looking {
    fn drop(&mut self) {
        self.0.done();
    }
}

/// How decoding a player's frames on a second decoder goes.
#[derive(Default)]
struct Twinning {
    /// Whether decoding a packet there panics.
    panics: bool,
    /// How many frames came out of it.
    decoded: usize,
    /// What a test sees of the one started last, for the tests that step
    /// the time as it decodes, on the GPU of a Mac.
    #[cfg(target_os = "macos")]
    seen: Option<Seen>,
}

/// How making a player's pictures goes.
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

impl Hooked {
    /// Whether one of its demux threads does as `does` says, of what it
    /// fills.
    fn works_on(&self, does: impl Fn(&Demuxer) -> bool) -> bool {
        let demuxers = self.demuxers.lock();
        demuxers
            .iter()
            .filter_map(Weak::upgrade)
            .any(|demuxer| does(&demuxer))
    }
}

impl Hooks for Hooked {
    fn rest_limits(&self) -> Limits {
        *self.limits.lock()
    }

    fn waking(&self, measured: Option<Duration>) -> Option<Duration> {
        measured.map(|measured| self.waking.lock().unwrap_or(measured))
    }

    fn resting(&self, rests: bool) {
        self.resting.store(rests, Ordering::Relaxed);
    }

    fn demuxing(&self, name: &str) {
        demux::hooks::demuxing(name);
    }

    fn fed<F: Feed>(&self, feed: F, name: &str) -> impl Feed + use<F> {
        let (seek, read) = (Arc::clone(&self.seek_held), Arc::clone(&self.read_held));
        demux::hooks::fed(feed, name, seek, read)
    }

    fn demux_starts(&self, demuxer: &Arc<Demuxer>) {
        let mut demuxers = self.demuxers.lock();
        demuxers.retain(|demuxer| demuxer.strong_count() > 0);
        demuxers.push(Arc::downgrade(demuxer));
    }

    fn opening(&self, source: &Source) {
        if let Source::File(path) = source {
            crate::external::hooks::held(&HELD_MEDIA, path);
        }
    }

    fn known(&self, source: &Source) {
        self.open.store(true, Ordering::Relaxed);
        crate::testing::changed();
        if let Source::File(path) = source {
            crate::external::hooks::held(&HELD_KNOWN, path);
        }
    }

    fn looking_for_cover(&self) {
        self.covers_looked_for.fetch_add(1, Ordering::Relaxed);
    }

    fn opening_cover(&self, path: &Path) {
        crate::external::hooks::held(&HELD_COVERS, path);
    }

    fn ringing(&self) {
        if let Some(gate) = self.opens.lock().take() {
            gate.open();
        }
    }

    fn waiting(&self, most: Option<Duration>) {
        *self.most.lock() = Some(most);
        self.waits.fetch_add(1, Ordering::Relaxed);
        // It asks its seeks itself, and takes the packets read, between
        // its waits: work it waits for is under way as it starts to wait.
        if !self.works_on(Demuxer::has_work) {
            self.idle_waits.fetch_add(1, Ordering::Relaxed);
        }
        crate::testing::changed();
    }

    fn sleeping(&self, till: Option<Instant>) {
        *self.sleeps_till.lock() = till;
        self.sleeps.fetch_add(1, Ordering::Relaxed);
        crate::testing::changed();
    }

    fn waited(&self) {
        self.ended.fetch_add(1, Ordering::Relaxed);
    }

    fn sound_queued(&self) {
        let gate = self.sound_queued.lock().clone();
        if let Some(gate) = gate {
            gate.pass();
        }
    }

    fn all_queued(&self) {
        let gate = self.all_queued.lock().clone();
        if let Some(gate) = gate {
            gate.pass();
        }
    }

    fn stop_interrupts(&self) {
        self.stops_interrupting.fetch_add(1, Ordering::Relaxed);
    }

    fn seek_interrupts(&self) {
        self.seeks_interrupting.fetch_add(1, Ordering::Relaxed);
        crate::testing::changed();
    }

    fn seek_waits_for_read(&self) {
        self.seeks_waiting.fetch_add(1, Ordering::Relaxed);
        crate::testing::changed();
    }

    fn decoding_takes(&self) -> Duration {
        *self.slowed.lock()
    }

    /// Take `took` of `time`, as a test slowed this thread by: the
    /// system's, or as the test moves its time on, which it can once this
    /// thread is taking it (`Shared::taking`).
    fn take(&self, time: &Time, took: Duration) {
        if took.is_zero() {
            return;
        }
        let until = time.now() + took;
        self.taking.lock().push(until);
        crate::testing::changed();
        time.sleep_until(until);
        let mut taking = self.taking.lock();
        if let Some(at) = taking.iter().position(|taken| *taken == until) {
            taking.swap_remove(at);
        }
        drop(taking);
        crate::testing::changed();
    }

    /// Wait at the gate a test holds it at, if one does, once.
    fn decoding(&self) {
        let gate = self.decoding_held.lock().take();
        if let Some(gate) = gate {
            gate.pass();
        }
    }

    fn converting(&self, time: &Time) {
        let slowed = self.converting.lock().slowed;
        self.take(time, slowed);
    }

    #[cfg(target_os = "macos")]
    fn converted<T>(&self, converted: anyhow::Result<T>) -> anyhow::Result<T> {
        let fails = self.converting.lock().fails;
        converted.and_then(|converted| match fails {
            true => Err(anyhow::anyhow!("failing for a test")),
            false => Ok(converted),
        })
    }

    fn making_apart(&self) {
        let panics = self.converting.lock().panics;
        assert!(!panics, "panicking for a test");
    }

    fn made_apart(&self) {
        self.converting.lock().made += 1;
    }

    fn own_decoded(&self, decoder: &Decoder) {
        if decoder.refused() {
            self.refused.store(true, Ordering::Relaxed);
        }
    }

    fn twin_declined(&self) {
        self.refused.store(true, Ordering::Relaxed);
    }

    fn twin_decoding(&self, time: &Time) {
        self.take(time, self.decoding_takes());
        let panics = self.twinning.lock().panics;
        assert!(!panics, "panicking for a test");
    }

    fn twin_decoded(&self) {
        self.twinning.lock().decoded += 1;
    }

    #[cfg(target_os = "macos")]
    fn twin_starts(&self, twin: &Decoding) {
        self.twinning.lock().seen = Some(twin.seen());
    }

    fn picking(&self, time: &Time) {
        let by = *self.picking.lock();
        self.take(time, by);
    }

    fn followed(&self) {
        self.followed.fetch_add(1, Ordering::Relaxed);
    }

    /// Work that the test's time waits for, till it's done.
    fn looking_for_files(&self) -> impl Send + use<> {
        let work = Work::started();
        *self.looking.lock() = Some(Arc::clone(&work));
        Looking(work)
    }

    /// The search held at a gate on this thread is settled for now.
    fn looking_here(&self) {
        if let Some(work) = &*self.looking.lock() {
            work.set_current();
        }
    }
}

impl Shared {
    /// Whether its media is open, and that's said, taken in by its player or
    /// not.
    pub fn is_open(&self) -> bool {
        self.hooks().open.load(Ordering::Relaxed)
    }

    /// Hold its decode thread at `gate` as it's to say all of its sound
    /// is queued, the last of it queued.
    pub fn hold_sound_queued(&self, gate: Arc<Gate>) {
        *self.hooks().sound_queued.lock() = Some(gate);
    }

    /// Hold its decode thread at `gate` as it's to say all of it is
    /// queued, each stream ended.
    pub fn hold_all_queued(&self, gate: Arc<Gate>) {
        *self.hooks().all_queued.lock() = Some(gate);
    }

    /// Hold its decode thread at `gate` in the middle of the next packet
    /// of its picture it decodes, once it has read the time that what
    /// decoding the packet takes is read from: as a busy machine holds
    /// it there.
    pub fn hold_decoding(&self, gate: Arc<Gate>) {
        *self.hooks().decoding_held.lock() = Some(gate);
    }

    /// Open `gate` the next time its decode thread is rung: by a test
    /// that looks again at what it does, or moves its time on.
    pub fn open_when_rung(&self, gate: Arc<Gate>) {
        *self.hooks().opens.lock() = Some(gate);
    }

    /// Have decoding each of the picture's packets take `each` at least.
    pub fn slow_decoding(&self, each: Duration) {
        *self.hooks().slowed.lock() = each;
    }

    /// How long decoding each of the picture's packets takes at least.
    pub fn slowed(&self) -> Duration {
        self.hooks().decoding_takes()
    }

    /// Take `took` of its time on this thread, as a thread a test slowed
    /// takes it (`Hooks::take`).
    pub fn take(&self, took: Duration) {
        self.hooks().take(self.time(), took);
    }

    /// Hold the next seek one of its demux threads carries out at `gate`,
    /// as a busy machine or a slow disk holds it.
    pub fn hold_seeking(&self, gate: Arc<Gate>) {
        *self.hooks().seek_held.lock() = Some(gate);
    }

    /// Hold the `nth` read, counted from 1, that one of its demux threads
    /// makes after its next seek at `gate`, as a slow disk holds it.
    pub fn hold_reading(&self, nth: usize, gate: Arc<Gate>) {
        *self.hooks().read_held.lock() = Some((nth, gate));
    }

    /// Whether one of its demux threads has a seek on its way: asked of
    /// it, and not landed yet.
    pub fn seek_on_its_way(&self) -> bool {
        self.hooks().works_on(Demuxer::seeking)
    }

    /// Whether one of its demux threads has work under way: a seek, or
    /// reading a file on (`Demuxer::has_work`).
    pub fn demuxing(&self) -> bool {
        self.hooks().works_on(Demuxer::has_work)
    }

    /// How many times it started to look for the cover of its file.
    pub fn covers_looked_for(&self) -> usize {
        self.hooks().covers_looked_for.load(Ordering::Relaxed)
    }

    /// Whether its search for the files beside its file is done, or a
    /// test holds it at a gate for now, if it looked for them: nothing
    /// for the test's time to wait for.
    pub fn looked_for_files(&self) -> bool {
        (self.hooks().looking.lock().as_ref()).is_none_or(|work| work.settled())
    }

    /// Whether a thread of its takes the time a test slowed it by now, and
    /// each that does goes on only once its time moves on: none's time
    /// has come, to wake to.
    pub fn taking(&self) -> bool {
        let now = self.time().now();
        let taking = self.hooks().taking.lock();
        !taking.is_empty() && taking.iter().all(|until| *until > now)
    }

    /// How many of its threads take the time a test slowed them by now,
    /// their time come or not.
    pub fn takers(&self) -> usize {
        self.hooks().taking.lock().len()
    }

    /// Have making each of its pictures take `each` at least.
    pub fn slow_converting(&self, each: Duration) {
        self.hooks().converting.lock().slowed = each;
    }

    /// Have converting its frames on the GPU fail.
    #[cfg(target_os = "macos")]
    pub fn fail_converting(&self) {
        self.hooks().converting.lock().fails = true;
    }

    /// Have making its pictures apart panic.
    pub fn panic_converting(&self) {
        self.hooks().converting.lock().panics = true;
    }

    /// Have picking the subtitles it opens with take `by` at least, once
    /// it's found they aren't chosen.
    pub fn slow_picking(&self, by: Duration) {
        *self.hooks().picking.lock() = by;
    }

    /// How many of its pictures were made apart.
    pub fn made_apart(&self) -> usize {
        self.hooks().converting.lock().made
    }

    /// Have decoding a packet on its second decoder panic.
    #[cfg(target_os = "macos")]
    pub fn panic_twin(&self) {
        self.hooks().twinning.lock().panics = true;
    }

    /// Whether the GPU declined its picture or failed on it since it
    /// opened, in its own decoder or the second: a VM's VideoToolbox
    /// refuses a stream now and then (`test_skipped::gpu_refused`).
    pub fn refused(&self) -> bool {
        self.hooks().refused.load(Ordering::Relaxed)
    }

    /// How many frames came out of its second decoder.
    pub fn decoded_twinned(&self) -> usize {
        self.hooks().twinning.lock().decoded
    }

    /// What a test sees of the second decoder started last, from when it
    /// started, before it was given anything.
    #[cfg(target_os = "macos")]
    pub fn twin_seen(&self) -> Option<Seen> {
        self.hooks().twinning.lock().seen.clone()
    }

    /// How many frames it queued following another player of the file.
    pub fn followed(&self) -> u64 {
        self.hooks().followed.load(Ordering::Relaxed)
    }

    /// Rest after `after` paused with nothing to do, letting go of the
    /// frames kept after resting `pictures_after`.
    pub fn rest_after(&self, after: Duration, pictures_after: Duration) {
        let mut limits = self.hooks().limits.lock();
        limits.after = after;
        limits.pictures_after = pictures_after;
    }

    /// Have waking it take `takes`, however long decoding took.
    pub fn wake_in(&self, takes: Duration) {
        *self.hooks().waking.lock() = Some(takes);
    }

    /// Let waking it take `most` at most.
    pub fn wake_within(&self, most: Duration) {
        self.hooks().limits.lock().wake_most = most;
    }

    /// Whether its video decoder rests.
    pub fn is_resting(&self) -> bool {
        self.hooks().resting.load(Ordering::Relaxed)
    }

    /// The cache its decode thread joined, for tests that look in it once
    /// it's decoded.
    pub fn joined(&self) -> Arc<FrameCache> {
        self.cache().expect("its file's cache joined")
    }

    /// How many times a read waiting on the network was told to give up
    /// for a seek.
    pub fn seeks_interrupting(&self) -> usize {
        self.hooks().seeks_interrupting.load(Ordering::Relaxed)
    }

    /// How many times a read waiting on the network went on though a seek
    /// waited for it.
    pub fn seeks_waiting(&self) -> usize {
        self.hooks().seeks_waiting.load(Ordering::Relaxed)
    }

    /// How many times a read waiting on the network was told to give up
    /// as the player went away, when asked: for a test, which asks once
    /// the player's gone.
    pub fn stops_interrupting(&self) -> impl Fn() -> usize + use<> {
        let stops = self.hooks().stops_interrupting.clone();
        move || stops.load(Ordering::Relaxed)
    }

    /// How many times the decode thread waited, to tell it sleeps.
    pub fn waits(&self) -> u64 {
        self.hooks().waits.load(Ordering::Relaxed)
    }

    /// How many times the decode thread waited for something to do, with
    /// no work under way in its demux threads.
    pub fn idle_waits(&self) -> u64 {
        self.hooks().idle_waits.load(Ordering::Relaxed)
    }

    /// How many times the decode thread slept in its waits, or slept on as
    /// its time moved on short of a wait's end.
    #[cfg(test)]
    pub fn sleeps(&self) -> u64 {
        self.hooks().sleeps.load(Ordering::Relaxed)
    }

    /// Till when the decode thread last slept in its wait by the system's
    /// clock, or none, till it's rung.
    #[cfg(test)]
    pub fn sleeps_till(&self) -> Option<Instant> {
        *self.hooks().sleeps_till.lock()
    }

    /// How long the decode thread's last wait was to last at most, or
    /// none, till it's rung.
    #[track_caller]
    pub fn sleeps_at_most(&self) -> Option<Duration> {
        self.hooks().most.lock().expect("it waited")
    }

    /// Ring the decode thread to look again at all it has to do, for a
    /// test that changed what it goes by: whether it has. It has once it
    /// starts a wait after the one the ring ends, the wait it's in or, if
    /// it's looking now, its next.
    pub fn ring_to_look_again(&self) -> impl Fn() -> bool + '_ {
        let ended = self.hooks().ended.load(Ordering::Relaxed);
        self.ring();
        move || self.waits() >= ended + 2
    }

    /// The frames decoded for the seek it's at and not taken yet, locked:
    /// none while the queue is an earlier seek's still.
    pub fn frames(&self) -> Option<MappedMutexGuard<'_, VecDeque<VideoFrame>>> {
        let serial = self.serial();
        MutexGuard::try_map(self.video.lock(), |queue| {
            (queue.serial == serial).then_some(&mut queue.frames)
        })
        .ok()
    }

    /// What kind the pictures converted last are.
    pub fn offered(&self) -> Offered {
        self.video.lock().offered
    }

    /// Whether the decode thread was woken since this, or its wait, last
    /// looked.
    pub fn rang(&self) -> bool {
        self.wake.look() == RUNG
    }

    /// Queue `frames` for the seek it's at, after those queued for it, as
    /// the decode thread does.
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

    /// Say the seek it's at, a skip, landed at `time`.
    pub fn land(&self, time: f64) {
        self.set_landed(self.serial(), time);
    }

    /// Give the file `chapters` in place of its own, once it's known.
    pub fn set_chapters(&self, chapters: Vec<crate::chapters::Chapter>) {
        self.update_info(move |info| info.chapters = chapters.into());
    }

    /// Have its video shown as having alpha, once its info's known.
    #[cfg(target_os = "macos")]
    pub fn set_alpha(&self) {
        self.update_info(|info| info.alpha = true);
    }
}
