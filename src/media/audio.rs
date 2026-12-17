//! The mixers players play into: one for each output.
//!
//! Decoders resample their audio to interleaved stereo `f32` at their
//! mixer's sample rate and push it into an [`AudioSource`]. The output
//! (`output.rs`) has the mixer sum all playing sources, apply per-player and
//! master volume, and report what it is playing back to each player's
//! [`Clock`] so video can follow the audio. A new output device may want
//! another sample rate, and a player may move to another mixer: either way
//! what is queued is converted to the new rate, and decoders resample to it
//! from then on.
//!
//! A player playing faster or slower is heard through its queue's
//! `Stretch`, at the same pitch, from the moment its speed changes.
//!
//! A player can run straight into another, its next file's (`then`): the
//! moment its file's sound runs out, partway through a mix, the other's
//! is heard from there on, with no gap, and plays from then on.
//!
//! The mixer runs on the output's real-time thread, so it neither allocates
//! nor frees, and waits for no other thread: what other threads do holding
//! the locks it takes is short, and a lock held longer than that it goes
//! on without, that player silent for the moment.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex, MutexGuard};

use super::clock::{Clock, Time};
use super::tempo::Stretch;

/// Channels every source delivers (interleaved L/R).
pub const SOURCE_CHANNELS: usize = 2;
/// Chunks a queue has room for from the start, so it seldom grows.
const QUEUE_CHUNKS: usize = 128;
/// Played chunks a decoder lets go of each time it queues another.
const LET_GO_AT_ONCE: usize = 8;
/// Players a mixer has room for from the start.
const SOURCES: usize = 16;
/// How long the mixer tries for a lock another thread has before going on
/// without it: what others do holding one takes far less, unless the
/// system put them to sleep meanwhile.
const LOCK_REACH: Duration = Duration::from_micros(50);

/// An `f32` that can be shared between threads without a lock.
pub struct AtomicF32(AtomicU32);

impl AtomicF32 {
    pub fn new(value: f32) -> Self {
        Self(AtomicU32::new(value.to_bits()))
    }

    pub fn load(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }

    pub fn store(&self, value: f32) {
        self.0.store(value.to_bits(), Ordering::Relaxed)
    }
}

pub struct AudioChunk {
    /// Media time of the first sample in `samples`.
    pub pts: f64,
    /// Interleaved stereo samples.
    pub samples: Vec<f32>,
    /// Read position, in frames (one frame = one sample per channel).
    pub pos: usize,
    /// The sample rate the samples were resampled to.
    pub rate: u32,
}

impl AudioChunk {
    fn frames(&self) -> usize {
        self.samples.len() / SOURCE_CHANNELS
    }

    fn played(&self) -> bool {
        self.pos >= self.frames()
    }

    /// What is left to play of it, at `rate`.
    fn resampled(&self, rate: u32) -> Self {
        let rest = &self.samples[self.pos * SOURCE_CHANNELS..];
        Self {
            pts: self.pts + self.pos as f64 / f64::from(self.rate),
            samples: resample(rest, self.rate, rate),
            pos: 0,
            rate,
        }
    }
}

/// Interleaved stereo `samples` at `from` Hz, at `to` Hz instead. Linear:
/// only what was already queued when the output changed goes through it;
/// decoders resample everything else properly.
fn resample(samples: &[f32], from: u32, to: u32) -> Vec<f32> {
    let frames = samples.len() / SOURCE_CHANNELS;
    if from == to || frames == 0 {
        return samples.to_vec();
    }
    let out_frames = (frames as u64 * u64::from(to) / u64::from(from)) as usize;
    let step = f64::from(from) / f64::from(to);
    let (input, _) = samples.as_chunks::<SOURCE_CHANNELS>();
    let mut out = Vec::with_capacity(out_frames * SOURCE_CHANNELS);
    for i in 0..out_frames {
        let x = i as f64 * step;
        let at = (x as usize).min(frames - 1);
        let next = (at + 1).min(frames - 1);
        let t = (x - at as f64) as f32;
        for (a, b) in input[at].iter().zip(&input[next]) {
            out.push(a + (b - a) * t);
        }
    }
    out
}

pub struct AudioQueue {
    /// What was decoded, in order. Chunks played through stay at the front
    /// until the decoder lets go of them, so the mixer frees nothing.
    pub chunks: VecDeque<AudioChunk>,
    /// Seek generation the queued samples belong to.
    pub serial: u64,
    /// Frames still waiting to be played.
    pub buffered_frames: usize,
    /// The sample rate the mixer plays at: every chunk is at it.
    pub rate: u32,
    /// What's heard faster or slower goes through, at the queue's rate.
    stretch: Stretch,
    /// Nothing more is coming for the seek, for now or for good: what the
    /// stretch holds is heard to its end.
    ended: bool,
    /// Nothing more is coming for good: its file's sound ends with what's
    /// queued, and what it runs into is heard straight after.
    finished: bool,
    /// Sound before this goes unheard as it's queued, as a frame step
    /// moved the clock past it with no seek.
    passed_to: Option<f64>,
}

impl AudioQueue {
    pub fn new(rate: u32) -> Self {
        Self {
            chunks: VecDeque::with_capacity(QUEUE_CHUNKS),
            serial: 0,
            buffered_frames: 0,
            rate,
            stretch: Stretch::new(rate),
            ended: false,
            finished: false,
            passed_to: None,
        }
    }

    /// Start again for `serial`, queueing into `fresh`; what was queued,
    /// to let go of once the lock is.
    fn clear(&mut self, serial: u64, fresh: VecDeque<AudioChunk>) -> VecDeque<AudioChunk> {
        self.buffered_frames = 0;
        self.serial = serial;
        self.stretch.reset();
        self.ended = false;
        self.finished = false;
        self.passed_to = None;
        std::mem::replace(&mut self.chunks, fresh)
    }

    /// Up to `LET_GO_AT_ONCE` chunks played through, off the front.
    fn take_played(&mut self) -> [Option<AudioChunk>; LET_GO_AT_ONCE] {
        let mut played = [const { None }; LET_GO_AT_ONCE];
        for slot in &mut played {
            if !self.chunks.front().is_some_and(AudioChunk::played) {
                break;
            }
            *slot = self.chunks.pop_front();
        }
        played
    }

    /// Queue `chunk`, converted to the queue's rate if the mixer changed
    /// rate while it was being decoded.
    pub fn push(&mut self, chunk: AudioChunk) {
        let mut chunk = if chunk.rate == self.rate {
            chunk
        } else {
            chunk.resampled(self.rate)
        };
        if let Some(time) = self.passed_to {
            let before = ((time - chunk.pts) * f64::from(self.rate)).max(0.0) as usize;
            chunk.pos = chunk.pos.max(before.min(chunk.frames()));
        }
        self.buffered_frames += chunk.frames() - chunk.pos;
        self.chunks.push_back(chunk);
    }

    /// Pass over what plays before `time`, unheard.
    fn skip_to(&mut self, time: f64) {
        self.stretch.reset();
        let rate = f64::from(self.rate);
        for chunk in self.chunks.iter_mut().filter(|chunk| !chunk.played()) {
            let left = chunk.frames() - chunk.pos;
            let from = chunk.pts + chunk.pos as f64 / rate;
            let skip = (((time - from) * rate).max(0.0) as usize).min(left);
            chunk.pos += skip;
            self.buffered_frames -= skip;
            if skip < left {
                break;
            }
        }
    }

    /// Pass over what plays before `time`, unheard, and what's queued
    /// before it yet.
    fn pass_over(&mut self, time: f64) {
        self.passed_to = Some(time);
        self.skip_to(time);
    }

    /// Convert what is queued to `rate`, which the mixer plays at now.
    fn set_rate(&mut self, rate: u32) {
        if rate == self.rate {
            return;
        }
        for chunk in &mut self.chunks {
            *chunk = chunk.resampled(rate);
        }
        self.buffered_frames = self.chunks.iter().map(AudioChunk::frames).sum();
        self.rate = rate;
        // What it held is let go of: a moment of sound.
        self.stretch = Stretch::new(rate);
    }

    /// Seconds still waiting to be played: what's queued, and what the
    /// stretch holds that it plays, all of it once nothing more is coming.
    pub fn buffered_seconds(&self) -> f64 {
        self.buffered_frames as f64 / f64::from(self.rate) + self.stretch.queued(self.ended)
    }

    /// Media time of the next frame that will be heard.
    fn read_pts(&self) -> Option<f64> {
        self.stretch.read_pts().or_else(|| {
            self.chunks
                .iter()
                .find(|chunk| !chunk.played())
                .map(|chunk| chunk.pts + chunk.pos as f64 / f64::from(self.rate))
        })
    }

    /// Add what's next into `mix` (interleaved stereo) at `gain`, as it
    /// is; how many frames it added, and the loudest sample.
    fn play_into(&mut self, mix: &mut [f32], gain: f32) -> (usize, f32) {
        let frames = mix.len() / SOURCE_CHANNELS;
        let mut peak = 0.0f32;
        let mut written = 0;
        for chunk in self.chunks.iter_mut().filter(|chunk| !chunk.played()) {
            if written == frames {
                break;
            }
            let n = (chunk.frames() - chunk.pos).min(frames - written);
            let src =
                &chunk.samples[chunk.pos * SOURCE_CHANNELS..(chunk.pos + n) * SOURCE_CHANNELS];
            let dst = &mut mix[written * SOURCE_CHANNELS..(written + n) * SOURCE_CHANNELS];
            peak = add(dst, src, gain).max(peak);
            chunk.pos += n;
            written += n;
            self.buffered_frames -= n;
        }
        (written, peak)
    }

    /// As `play_into`, but at `speed`, through the stretch.
    fn stretch_into(&mut self, mix: &mut [f32], gain: f32, speed: f64) -> (usize, f32) {
        let frames = mix.len() / SOURCE_CHANNELS;
        let mut peak = 0.0f32;
        let mut written = 0;
        while written < frames {
            if self.stretch.ready().is_empty() && !self.next_window(speed) {
                break;
            }
            let ready = self.stretch.ready();
            let n = (ready.len() / SOURCE_CHANNELS).min(frames - written);
            let dst = &mut mix[written * SOURCE_CHANNELS..(written + n) * SOURCE_CHANNELS];
            peak = add(dst, &ready[..n * SOURCE_CHANNELS], gain).max(peak);
            self.stretch.take(n);
            written += n;
        }
        (written, peak)
    }

    /// Make the stretch's next window ready at `speed`, fed what it wants
    /// of what's queued, or once that's all and nothing more is coming,
    /// silence after it. Whether it could.
    fn next_window(&mut self, speed: f64) -> bool {
        if !self.stretch.is_finishing() {
            self.feed_stretch();
            if self.ended && self.stretch.wants() > 0 {
                self.stretch.finish();
            }
        }
        self.stretch.step(speed)
    }

    /// Feed the stretch what it wants of what's queued.
    fn feed_stretch(&mut self) {
        let rate = f64::from(self.rate);
        for chunk in self.chunks.iter_mut().filter(|chunk| !chunk.played()) {
            if self.stretch.wants() == 0 {
                break;
            }
            let pts = chunk.pts + chunk.pos as f64 / rate;
            let taken = self
                .stretch
                .feed(pts, &chunk.samples[chunk.pos * SOURCE_CHANNELS..]);
            chunk.pos += taken;
            self.buffered_frames -= taken;
        }
    }
}

/// Add `src` into `dst` at `gain`; the loudest of `src`.
fn add(dst: &mut [f32], src: &[f32], gain: f32) -> f32 {
    let mut peak = 0.0f32;
    for (d, s) in dst.iter_mut().zip(src) {
        peak = peak.max(s.abs());
        *d += s * gain;
    }
    peak
}

/// What a player's queue holds, as of its last change, for those that
/// only read it: they needn't take the lock the mixer waits on.
struct Published {
    /// The seek generation what's queued is for.
    serial: AtomicU64,
    /// Seconds still to be heard, as `AudioQueue::buffered_seconds`: an
    /// `f64`'s bits.
    seconds: AtomicU64,
    /// The rate it's queued at.
    rate: AtomicU32,
}

/// One player's connection to the mixer.
pub struct AudioSource {
    /// What the decoder has resampled, at the mixer's rate (which its
    /// decoder must resample to). Changed only by this source's own, which
    /// say what it holds then.
    pub queue: Mutex<AudioQueue>,
    published: Published,
    /// Woken each time its decoder or player changes what's queued, for a
    /// test that waits for sound.
    #[cfg(test)]
    queue_changed: Condvar,
    /// The seek generation the player currently wants to hear.
    pub serial: Arc<AtomicU64>,
    pub clock: Arc<Clock>,
    pub playing: AtomicBool,
    pub volume: AtomicF32,
    pub muted: AtomicBool,
    /// How fast it plays: 1 at its own speed.
    pub speed: AtomicF32,
    /// How much later than the picture the sound is heard, in seconds
    /// (negative: earlier). The clock, which the picture follows, is kept
    /// that far ahead of what is heard.
    pub delay: AtomicF32,
    /// Peak level of the last callback, for the level meter.
    pub peak: AtomicF32,
    /// Its sound plays on a device a cast sends it to, which keeps the
    /// clock: what is queued here goes unheard as the clock passes it.
    pub elsewhere: AtomicBool,
    /// What's heard straight after its file's sound runs out: the next
    /// file's, waiting till then, and playing from then on. Set by its
    /// player.
    pub then: Mutex<Option<Arc<AudioSource>>>,
    /// It was run into by the one before it, which ran out: its sound
    /// plays, though its player waits.
    pub run_into: AtomicBool,
    /// The seek the one that ran into it was at as it ran out.
    pub run_into_from: AtomicU64,
    /// It was run into in this mix, after the one before it ran out, and
    /// mixed from there: not again from the start.
    run_into_now: AtomicBool,
}

impl AudioSource {
    pub fn new(clock: Arc<Clock>, serial: Arc<AtomicU64>, sample_rate: u32, volume: f32) -> Self {
        Self {
            queue: Mutex::new(AudioQueue::new(sample_rate)),
            published: Published {
                serial: AtomicU64::new(0),
                seconds: AtomicU64::new(0.0_f64.to_bits()),
                rate: AtomicU32::new(sample_rate),
            },
            #[cfg(test)]
            queue_changed: Condvar::new(),
            serial,
            clock,
            playing: AtomicBool::new(false),
            volume: AtomicF32::new(volume),
            muted: AtomicBool::new(false),
            speed: AtomicF32::new(1.0),
            delay: AtomicF32::new(0.0),
            peak: AtomicF32::new(0.0),
            elsewhere: AtomicBool::new(false),
            then: Mutex::new(None),
            run_into: AtomicBool::new(false),
            run_into_from: AtomicU64::new(0),
            run_into_now: AtomicBool::new(false),
        }
    }

    /// The rate to resample to: the mixer's, as the queue last had it,
    /// taking no lock.
    pub fn sample_rate(&self) -> u32 {
        self.published.rate.load(Ordering::Relaxed)
    }

    /// Seconds queued and not yet heard, and the seek they're for, as the
    /// queue last had them, taking no lock.
    pub fn queued(&self) -> (u64, f64) {
        let serial = self.published.serial.load(Ordering::Acquire);
        let seconds = f64::from_bits(self.published.seconds.load(Ordering::Relaxed));
        (serial, seconds)
    }

    /// Say what `queue`, just changed, holds now, for those that only
    /// read it.
    fn publish(&self, queue: &AudioQueue) {
        let seconds = queue.buffered_seconds().to_bits();
        self.published.seconds.store(seconds, Ordering::Relaxed);
        self.published.rate.store(queue.rate, Ordering::Relaxed);
        self.published.serial.store(queue.serial, Ordering::Release);
        #[cfg(test)]
        self.queue_changed.notify_all();
    }

    /// As `publish`, for a change its decoder or player made, not the
    /// mixer: a test waiting for it is woken.
    fn changed(&self, queue: &AudioQueue) {
        self.publish(queue);
        #[cfg(test)]
        {
            self.queue_changed.notify_all();
            crate::testing::changed();
        }
    }

    /// Until `seconds` of sound are queued for the seek its player wants
    /// to hear, or all there is: for a test, which mixes no sooner.
    #[cfg(test)]
    pub fn wait_queued(&self, seconds: f64) {
        let mut queue = self.queue.lock();
        while !self.has_queued(&queue, seconds) {
            self.queue_changed.wait(&mut queue);
        }
    }

    /// Until less than `seconds` of sound is queued, as it's heard: for a
    /// test.
    #[cfg(test)]
    pub fn wait_queued_below(&self, seconds: f64) {
        let mut queue = self.queue.lock();
        while queue.buffered_seconds() >= seconds {
            self.queue_changed.wait(&mut queue);
        }
    }

    /// Whether `queue`, its own, holds `seconds` of sound for the seek its
    /// player wants to hear, or all there is.
    #[cfg(test)]
    fn has_queued(&self, queue: &AudioQueue, seconds: f64) -> bool {
        queue.serial == self.serial.load(Ordering::Acquire)
            && (queue.buffered_seconds() >= seconds || queue.ended)
    }

    /// Pass over the sound that goes with the picture before `time`,
    /// queued or to be, as a frame step moved the clock there with no
    /// seek; not that of a seek other than the one it wants to hear.
    pub fn pass_over(&self, time: f64) {
        let mut queue = self.queue.lock();
        if queue.serial == self.serial.load(Ordering::Acquire) {
            queue.pass_over(time - f64::from(self.delay.load()));
            self.changed(&queue);
        }
    }

    /// Convert what's queued to `rate`, which the mixer plays at now.
    fn set_rate(&self, rate: u32) {
        let mut queue = self.queue.lock();
        queue.set_rate(rate);
        self.changed(&queue);
    }

    /// Queue `chunk`, letting go of some that played. Should the mixer
    /// have changed rate since it was decoded, it is converted with the
    /// lock let go.
    pub fn push(&self, mut chunk: AudioChunk) {
        let played = loop {
            let mut queue = self.queue.lock();
            if chunk.rate == queue.rate {
                let played = queue.take_played();
                queue.push(chunk);
                self.changed(&queue);
                break played;
            }
            let rate = queue.rate;
            drop(queue);
            chunk = chunk.resampled(rate);
        };
        drop(played);
    }

    /// Nothing more is coming for the seek `serial`, for now or for good:
    /// what's queued is heard to its end, at any speed.
    pub fn end(&self, serial: u64) {
        let mut queue = self.queue.lock();
        if queue.serial == serial {
            queue.ended = true;
            self.changed(&queue);
        }
    }

    /// Every sample of its file for the seek `serial` is queued: what's
    /// queued is heard to its end, and then what it runs into (`then`).
    pub fn finish(&self, serial: u64) {
        let mut queue = self.queue.lock();
        if queue.serial == serial {
            queue.ended = true;
            queue.finished = true;
            self.changed(&queue);
        }
    }

    /// Start again for the seek `serial`: what was queued is let go of.
    pub fn clear(&self, serial: u64) {
        let fresh = VecDeque::with_capacity(QUEUE_CHUNKS);
        let old = {
            let mut queue = self.queue.lock();
            let old = queue.clear(serial, fresh);
            self.changed(&queue);
            old
        };
        drop(old);
    }
}

/// `lock`, unless another thread keeps it longer than `reach`; with no
/// reach, however long it keeps it.
fn within_reach<T>(lock: &Mutex<T>, reach: Option<Duration>) -> Option<MutexGuard<'_, T>> {
    let Some(reach) = reach else {
        return Some(lock.lock());
    };
    let start = Instant::now();
    loop {
        if let Some(guard) = lock.try_lock() {
            return Some(guard);
        }
        if start.elapsed() >= reach {
            return None;
        }
        std::hint::spin_loop();
    }
}

/// State shared between the UI thread, decoder threads and the audio callback.
pub struct Mixer {
    sample_rate: AtomicU32,
    sources: Mutex<Vec<Arc<AudioSource>>>,
    master_volume: AtomicF32,
    /// How long it tries for a lock another thread has before going on
    /// without it, in a test: `LOCK_REACH`, or for one that mustn't miss
    /// sound for a thread the system put to sleep, as long as it takes.
    #[cfg(test)]
    reach: Option<Duration>,
    /// The time it keeps playing nowhere by, as its players do.
    time: Time,
    /// Rung as a player starts playing into it or joins it, or the output
    /// mixing it stops, for an output with nothing to hear it, which
    /// sleeps while nothing plays (`sleep_till_played`).
    rung: Mutex<bool>,
    ringing: Condvar,
    /// Whether an output with nothing to hear it sleeps, as nothing plays.
    #[cfg(test)]
    asleep: AtomicBool,
    /// How many times it fell asleep, rung or not.
    #[cfg(test)]
    naps: AtomicU64,
    /// Whether a test mixes it as it moves its time on (`mix_driven`),
    /// nothing else mixing it.
    #[cfg(test)]
    driven: AtomicBool,
}

impl Mixer {
    /// On the system's time.
    pub fn new(sample_rate: u32, master_volume: f32) -> Arc<Self> {
        Self::on(sample_rate, master_volume, Time::System)
    }

    /// As `new`, playing nowhere by `time`.
    pub fn on(sample_rate: u32, master_volume: f32, time: Time) -> Arc<Self> {
        Arc::new(Self {
            sample_rate: AtomicU32::new(sample_rate),
            sources: Mutex::new(Vec::with_capacity(SOURCES)),
            master_volume: AtomicF32::new(master_volume.clamp(0.0, 1.0)),
            #[cfg(test)]
            reach: Some(LOCK_REACH),
            time,
            rung: Mutex::new(false),
            ringing: Condvar::new(),
            #[cfg(test)]
            asleep: AtomicBool::new(false),
            #[cfg(test)]
            naps: AtomicU64::new(0),
            #[cfg(test)]
            driven: AtomicBool::new(false),
        })
    }

    /// Have `source`, its own, play or not, `playing`, waking an output
    /// with nothing to hear it, which sleeps while nothing plays.
    pub fn set_playing(&self, source: &AudioSource, playing: bool) {
        source.playing.store(playing, Ordering::Relaxed);
        if playing {
            self.ring();
        }
    }

    /// Wake an output with nothing to hear it, asleep while nothing
    /// played, to look again.
    pub(crate) fn ring(&self) {
        *self.rung.lock() = true;
        self.ringing.notify_all();
    }

    /// Whether a player plays into it, here or as a cast plays it.
    fn plays(&self) -> bool {
        (self.sources.lock().iter()).any(|source| source.playing.load(Ordering::Relaxed))
    }

    /// For an output with nothing to hear it: sleep while nothing plays,
    /// till a player starts or it's told to `stop`, as it rings then:
    /// whether it slept.
    pub(crate) fn sleep_till_played(&self, stop: &AtomicBool) -> bool {
        let mut rung = self.rung.lock();
        *rung = false;
        let mut slept = false;
        // Rung once it's told, which it looks at holding the bell, so a
        // ring after it looked waits till it sleeps.
        while !stop.load(Ordering::Relaxed) && !self.plays() {
            #[cfg(test)]
            self.fall_asleep(true);
            slept = true;
            while !*rung {
                self.ringing.wait(&mut rung);
            }
            *rung = false;
        }
        #[cfg(test)]
        self.fall_asleep(false);
        slept
    }

    /// Say whether an output with nothing to hear it sleeps.
    #[cfg(test)]
    fn fall_asleep(&self, asleep: bool) {
        self.asleep.store(asleep, Ordering::Relaxed);
        if asleep {
            self.naps.fetch_add(1, Ordering::Relaxed);
        }
        crate::testing::changed();
    }

    /// How many times an output with nothing to hear it fell asleep.
    #[cfg(test)]
    pub fn naps(&self) -> u64 {
        self.naps.load(Ordering::Relaxed)
    }

    /// Whether an output with nothing to hear it sleeps, as nothing plays.
    #[cfg(test)]
    pub fn asleep(&self) -> bool {
        self.asleep.load(Ordering::Relaxed)
    }

    /// How long it tries for a lock another thread has before going on
    /// without it: `LOCK_REACH` as the app runs.
    #[cfg(not(test))]
    fn reach(&self) -> Option<Duration> {
        Some(LOCK_REACH)
    }

    /// How long it tries for a lock another thread has, in a test: while
    /// the test drives it, as long as it takes. A step's sound is mixed
    /// in an instant, so a thread the system puts to sleep with a lock
    /// would take the whole step from it, where a device misses a period.
    #[cfg(test)]
    fn reach(&self) -> Option<Duration> {
        if self.driven.load(Ordering::Relaxed) {
            return None;
        }
        self.reach
    }

    /// The time it plays nowhere by.
    pub fn time(&self) -> &Time {
        &self.time
    }

    /// Say whether a test mixes it from now on, nothing else mixing it.
    #[cfg(test)]
    pub fn set_driven(&self, driven: bool) {
        self.driven.store(driven, Ordering::Relaxed);
    }

    /// Mix what plays in the `by` its time just moved on by, `PERIOD` at
    /// a time, each mixed as it was heard, as an output playing nowhere
    /// does: if a test mixes it (`set_driven`).
    #[cfg(test)]
    pub fn mix_driven(&self, by: Duration) {
        /// How much is mixed at once.
        const PERIOD: Duration = Duration::from_millis(10);
        if !self.driven.load(Ordering::Relaxed) {
            return;
        }
        let rate = f64::from(self.sample_rate());
        let start = self.time.now() - by;
        let mut mix = Vec::new();
        let mut mixed = Duration::ZERO;
        while mixed < by {
            let period = PERIOD.min(by - mixed);
            let frames = (period.as_secs_f64() * rate).round() as usize;
            mix.resize(frames * SOURCE_CHANNELS, 0.0);
            self.mix(&mut mix, 0.0, start + mixed);
            mixed += period;
        }
    }

    /// The rate it plays at, and players resample to.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate.load(Ordering::Acquire)
    }

    /// Play at `rate` from now on, for an output that wants it: what every
    /// player has queued is converted to it.
    pub fn set_sample_rate(&self, rate: u32) {
        self.sample_rate.store(rate, Ordering::Release);
        // Converted with the list let go, which the mixer needs.
        let sources = self.sources.lock().clone();
        for source in sources {
            source.set_rate(rate);
        }
    }

    /// Mix `source` in, converting what it has queued to this mixer's
    /// rate, as it may come from another.
    pub fn add_source(&self, source: Arc<AudioSource>) {
        loop {
            // Converted before it is mixed in, holding nothing up.
            let rate = self.sample_rate();
            source.set_rate(rate);
            let mut sources = self.sources.lock();
            // A change of rate meanwhile would have passed it by.
            if self.sample_rate() == rate {
                sources.push(source);
                drop(sources);
                // It may play already.
                self.ring();
                return;
            }
        }
    }

    pub fn remove_source(&self, source: &Arc<AudioSource>) {
        let removed = {
            let mut sources = self.sources.lock();
            let at = sources.iter().position(|s| Arc::ptr_eq(s, source));
            at.map(|at| sources.remove(at))
        };
        drop(removed);
    }

    pub fn set_master_volume(&self, volume: f32) {
        self.master_volume.store(volume.clamp(0.0, 1.0));
    }

    /// A mixer with no audio device behind it; tests pull samples with [`Mixer::mix`].
    #[cfg(test)]
    pub fn detached(sample_rate: u32) -> Arc<Self> {
        Self::new(sample_rate, 1.0)
    }

    /// As `detached`, but it waits for each lock as long as another thread
    /// has it: for tests that mix as fast as sound is queued.
    #[cfg(test)]
    pub fn patient(sample_rate: u32) -> Arc<Self> {
        Arc::new(Self {
            reach: None,
            ..Arc::into_inner(Self::detached(sample_rate)).unwrap()
        })
    }

    /// Its master volume, for tests.
    #[cfg(test)]
    pub fn master_volume(&self) -> f32 {
        self.master_volume.load()
    }

    /// How many players it mixes, for tests and the telemetry window.
    #[cfg(any(test, debug_assertions))]
    pub fn source_count(&self) -> usize {
        self.sources.lock().len()
    }

    /// Fill `mix` (interleaved stereo) with the sum of all playing sources.
    pub(crate) fn mix(&self, mix: &mut [f32], latency: f64, now: Instant) {
        mix.fill(0.0);
        let master = self.master_volume.load();

        let Some(sources) = within_reach(&self.sources, self.reach()) else {
            return;
        };
        for source in sources.iter() {
            // Run into by the one before it, and mixed from where that ran
            // out.
            if source.run_into_now.load(Ordering::Relaxed) {
                continue;
            }
            if !source.playing.load(Ordering::Relaxed) {
                source.peak.store(0.0);
                continue;
            }
            let Some(mut queue) = within_reach(&source.queue, self.reach()) else {
                source.peak.store(0.0);
                continue;
            };
            let queue = &mut *queue;
            // Samples from before the latest seek must never be heard.
            if queue.serial != source.serial.load(Ordering::Acquire) {
                continue;
            }
            let delay = f64::from(source.delay.load());
            if source.elsewhere.load(Ordering::Relaxed) {
                if let Some(now) = source.clock.try_now() {
                    queue.skip_to(now - delay);
                    source.publish(queue);
                }
                source.peak.store(0.0);
                continue;
            }
            let speed = f64::from(source.speed.load());
            if let Some(pts) = queue.read_pts() {
                // What we write now is heard `latency` seconds from now,
                // as far again on at its speed, and goes with the picture
                // `delay` seconds later.
                source.clock.sync(pts - latency * speed + delay, now);
            }
            let written = play(source, queue, mix, master);
            // Its file's sound ran out partway through: what it runs into
            // is heard from there. Or right at the end, nothing left: what
            // it runs into is heard from the next mix on, run into now, as
            // its player, which sees it ran out, may stop it before then.
            let ran_out = written < mix.len() / SOURCE_CHANNELS || queue.buffered_seconds() == 0.0;
            if ran_out && queue.finished {
                run_on(
                    source,
                    queue.serial,
                    &mut mix[written * SOURCE_CHANNELS..],
                    master,
                    self.reach(),
                );
            }
        }
        for source in sources.iter() {
            source.run_into_now.store(false, Ordering::Relaxed);
        }
    }
}

/// Add what `source` has queued (`queue`) into `mix` at its volume and the
/// `master` one, at its speed: how many frames it added. The meter shows
/// its own level, before the master volume.
fn play(source: &AudioSource, queue: &mut AudioQueue, mix: &mut [f32], master: f32) -> usize {
    let level_gain = if source.muted.load(Ordering::Relaxed) {
        0.0
    } else {
        source.volume.load()
    };
    let gain = level_gain * master;
    let speed = f64::from(source.speed.load());
    // Once a stretch has some, it plays on through it, at its own speed
    // too, so what it holds is heard.
    let (written, peak) = if speed != 1.0 || queue.stretch.is_active() {
        queue.stretch_into(mix, gain, speed)
    } else {
        queue.play_into(mix, gain)
    };
    source.publish(queue);
    source.peak.store(peak * level_gain);
    written
}

/// `source`'s file's sound ran out at the seek `serial`, as far into the
/// mix as `rest` starts: what it runs into (`AudioSource::then`), waiting,
/// is heard from there, and plays from then on. Not one that plays
/// already, nor one with nothing queued yet. Locks are tried for `reach`.
fn run_on(
    source: &AudioSource,
    serial: u64,
    rest: &mut [f32],
    master: f32,
    reach: Option<Duration>,
) {
    let Some(then) = within_reach(&source.then, reach) else {
        return;
    };
    let Some(next) = then.as_deref() else {
        return;
    };
    if next.playing.load(Ordering::Relaxed) || next.elsewhere.load(Ordering::Relaxed) {
        return;
    }
    let Some(mut queue) = within_reach(&next.queue, reach) else {
        return;
    };
    let queue = &mut *queue;
    if queue.serial != next.serial.load(Ordering::Acquire) || queue.buffered_frames == 0 {
        return;
    }
    next.run_into_from.store(serial, Ordering::Relaxed);
    next.run_into.store(true, Ordering::Release);
    next.run_into_now.store(true, Ordering::Relaxed);
    next.playing.store(true, Ordering::Relaxed);
    play(next, queue, rest, master);
}

#[cfg(test)]
#[path = "tests/audio.rs"]
mod tests;
