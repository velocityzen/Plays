//! The mixer, which adds up the sound of all players.
//!
//! Each output has one [`Mixer`], and each player has one [`AudioSource`] in
//! it. A decoder resamples its audio to interleaved stereo `f32` at the sample
//! rate of the mixer and pushes it into the source. The output calls
//! [`Mixer::mix`], which adds up all sources that play and applies their
//! volumes. The mixer also reports the position that is heard to the [`Clock`]
//! of each player, so that the video can follow the audio.
//!
//! Each seek of a player has a number, its serial. The mixer plays only
//! samples that have the serial of the latest seek.
//!
//! # Sample rate
//!
//! A new output device can need another sample rate, and a player can move to
//! another mixer. In both cases, the queued audio is converted to the new
//! rate, and the decoder uses the new rate from then on.
//!
//! # Speed
//!
//! A player that plays faster or slower keeps its pitch. A new speed is heard
//! immediately, also for audio that is already queued.
//!
//! With [`Effects::skip_silence`], the pauses in the sound play at
//! [`MAX_SPEED`]. The decoder finds them ([`AudioChunk::pauses`]). The clock
//! runs as fast as what is heard, so the picture stays with the sound.
//!
//! # Effects
//!
//! With an effect on ([`AudioSource::set_effects`]), or a volume above 100%,
//! the sound goes through an effect chain ([`effects::Chain`]), after the
//! change of the speed. Otherwise the samples do not change, except for the
//! volume. The chain takes sound from the queue a few milliseconds early, so
//! its look-ahead does not delay the sound.
//!
//! The dialogue boost works in the decoder, where the sound still has its
//! center channel. The chain only limits what it made too loud.
//!
//! # Playback without gaps
//!
//! A source can continue with the source of the next file, which is set with
//! [`Mixer::run_into`]. The next source starts at the exact sample where the
//! first one ends, even in the middle of a mix.
//!
//! # Threads
//!
//! A decoder thread sleeps while its queue is full. A call that starts a
//! source therefore also wakes its decoder, through [`Rung`]. The clock of a
//! player does not run past the queued sound, so its position never gets ahead
//! of the audio.
//!
//! The mixer runs on the real-time thread of the output, so it does not
//! allocate or free memory. It also does not wait long for a lock. If another
//! thread holds the lock of a player for too long, that player is silent for a
//! moment.

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use effects::{Chain, Effects, MAX_FEED, Shape, loudness_gain};
use parking_lot::{Condvar, Mutex, MutexGuard};

use super::clock::{Clock, Time};
use super::pace::Pace;
use super::spectrum::Heard;
use super::tempo::{MAX_SPEED, Stretch};
use test_hooks::{Unhooked, changed};

/// The number of channels of every source. The samples are interleaved: left,
/// then right.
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

/// An `f32` that threads can share without a lock.
pub struct AtomicF32(AtomicU32);

impl AtomicF32 {
    /// Creates a shared number with the value `value`.
    pub fn new(value: f32) -> Self {
        Self(AtomicU32::new(value.to_bits()))
    }

    /// Returns the current value.
    pub fn load(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }

    /// Replaces the current value.
    pub fn store(&self, value: f32) {
        self.0.store(value.to_bits(), Ordering::Relaxed)
    }
}

/// A block of decoded audio.
pub struct AudioChunk {
    /// The media time of the first sample, in seconds.
    pub pts: f64,
    /// The samples, as interleaved stereo.
    pub samples: Vec<f32>,
    /// The read position in frames. A frame is one sample for each channel.
    pub pos: usize,
    /// The sample rate of `samples`, in Hz.
    pub rate: u32,
    /// Whether the dialogue boost made the samples louder, so that some can be
    /// past full scale.
    pub boosted: bool,
    /// The pauses that are known since this chunk, as media times in seconds. A
    /// pause can start in the chunks before it, but it ends well before the end
    /// of this one.
    pub pauses: Vec<Range<f64>>,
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
            boosted: self.boosted,
            pauses: self.pauses.clone(),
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

/// Whether more sound is coming for a seek, past what's queued.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Coming {
    #[default]
    More,
    /// None for now: what the stretch holds is heard to its end.
    NoneForNow,
    /// None for good: its file's sound ends with what's queued, heard to
    /// its end, and what it runs into is heard straight after.
    NoneForGood,
}

/// The decoded audio of one player that waits for playback.
struct AudioQueue {
    /// The decoded audio, in playback order.
    ///
    /// Chunks that were played stay at the front until the decoder removes
    /// them, so that the mixer does not have to free memory.
    chunks: VecDeque<AudioChunk>,
    /// The serial of the seek that the queued samples belong to.
    serial: u64,
    /// The number of frames in `chunks` that were not played yet.
    buffered_frames: usize,
    /// The sample rate of the mixer, in Hz. All chunks have this rate.
    rate: u32,
    /// What's heard faster or slower goes through, at the queue's rate.
    stretch: Stretch,
    /// What's heard with an effect goes through, after the stretch, and
    /// what's on its way there.
    chain: Chain,
    block: Vec<f32>,
    /// The effects that are on.
    effects: Effects,
    /// The loudness of the sound in LUFS, if it's known, as the mixer last
    /// heard.
    loudness: Option<f32>,
    /// The media time where what the chain holds ends.
    held_to: f64,
    /// How fast the last of what was taken for the output plays.
    pace: Pace,
    coming: Coming,
    /// Sound before this goes unheard as it's queued, as a frame step
    /// moved the clock past it with no seek.
    passed_to: Option<f64>,
    /// Media time what was queued last ends at.
    until: Option<f64>,
}

impl AudioQueue {
    /// An empty queue with the sample rate `rate`, in Hz.
    fn new(rate: u32) -> Self {
        Self {
            chunks: VecDeque::with_capacity(QUEUE_CHUNKS),
            serial: 0,
            buffered_frames: 0,
            rate,
            stretch: Stretch::new(rate),
            chain: Chain::new(rate),
            block: vec![0.0; MAX_FEED * SOURCE_CHANNELS],
            effects: Effects::default(),
            loudness: None,
            held_to: 0.0,
            pace: Pace::new(),
            coming: Coming::default(),
            passed_to: None,
            until: None,
        }
    }

    /// Start again for `serial`, queueing into `fresh`; what was queued,
    /// to let go of once the lock is.
    fn clear(&mut self, serial: u64, fresh: VecDeque<AudioChunk>) -> VecDeque<AudioChunk> {
        self.buffered_frames = 0;
        self.serial = serial;
        self.stretch.reset();
        self.chain.reset();
        self.pace.clear();
        self.coming = Coming::More;
        self.passed_to = None;
        self.until = None;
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

    /// Adds `chunk` to the end of the queue.
    ///
    /// The chunk is converted if its sample rate is not the rate of the queue.
    /// This happens if the mixer changed its rate while the chunk was decoded.
    fn push(&mut self, chunk: AudioChunk) {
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
        self.until = Some(chunk.pts + chunk.frames() as f64 / f64::from(self.rate));
        self.chunks.push_back(chunk);
    }

    /// Pass over what plays before `time`, unheard.
    fn skip_to(&mut self, time: f64) {
        self.stretch.reset();
        self.chain.reset();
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
        self.chain = Chain::new(rate);
    }

    /// Returns how many seconds of audio still wait for playback.
    ///
    /// This includes the audio that is inside the time stretcher, which
    /// changes the speed, and inside the effect chain.
    fn buffered_seconds(&self) -> f64 {
        let ending = self.coming != Coming::More;
        // Of a chain that waits for more, only what it can play without it.
        let chained = if ending {
            self.chain.held()
        } else {
            self.chain.ready()
        };
        self.buffered_frames as f64 / f64::from(self.rate)
            + self.stretch.queued(ending)
            + self.chain_seconds(chained)
    }

    /// How much of the media the last `frames` that the chain took are, in
    /// seconds.
    fn chain_seconds(&self, frames: usize) -> f64 {
        self.pace.last(self.seconds(frames), 1.0).0
    }

    /// How long `frames` are heard, in seconds.
    fn seconds(&self, frames: usize) -> f64 {
        frames as f64 / f64::from(self.rate)
    }

    /// Media time of what was given to the output `latency` seconds before the
    /// next frame: at `speed`, where it isn't known how fast that played.
    fn heard_before(&self, latency: f64, speed: f64) -> Option<f64> {
        let held = self.chain.held();
        let to = match held {
            0 => self.next_pts()?,
            _ => self.held_to,
        };
        Some(to - self.pace.last(self.seconds(held) + latency, speed).0)
    }

    /// How fast that plays which was given to the output `latency` seconds
    /// before the last `written` frames, as `heard_before`.
    fn speed_before(&self, written: usize, latency: f64, speed: f64) -> f64 {
        let since = self.seconds(self.chain.held() + written) + latency;
        self.pace.last(since, speed).1
    }

    /// How fast what's next plays, its player playing at `speed`: a pause as
    /// fast as can be, but no further than to its end.
    fn next_speed(&self, speed: f64) -> f64 {
        if !self.effects.skip_silence {
            return speed;
        }
        let Some(from) = self.next_pts() else {
            return speed;
        };
        let step = self.stretch.step_seconds();
        let waiting = self.chunks.iter().filter(|chunk| !chunk.played());
        let mut to = from;
        for pause in waiting.flat_map(|chunk| &chunk.pauses) {
            if pause.start <= to {
                to = to.max(pause.end);
            }
            if to - from >= step * MAX_SPEED {
                break;
            }
        }
        ((to - from) / step).min(MAX_SPEED).max(speed)
    }

    /// Media time of the next frame to take, which what the chain holds is
    /// heard before.
    fn next_pts(&self) -> Option<f64> {
        self.stretch.read_pts().or_else(|| {
            self.chunks
                .iter()
                .find(|chunk| !chunk.played())
                .map(|chunk| chunk.pts + chunk.pos as f64 / f64::from(self.rate))
        })
    }

    /// How what's next is played at `volume`: with the effects that are on.
    fn shape(&self, volume: f32) -> Shape {
        let mut waiting = self.chunks.iter().filter(|chunk| !chunk.played());
        let loudness = self.loudness.filter(|_| self.effects.same_loudness);
        Shape {
            volume,
            loudness: loudness.map_or(1.0, loudness_gain),
            night_mode: self.effects.night_mode,
            bands: self.effects.equalizer.heard(),
            too_loud: waiting.any(|chunk| chunk.boosted),
        }
    }

    /// Add what's next into `mix`, as `shape` has it, at `speed`, through the
    /// chain where it's needed, `heard` keeping it: how many frames it added,
    /// and the loudest sample before its volume.
    fn play_into(
        &mut self,
        mix: &mut [f32],
        shape: &Shape,
        speed: f64,
        heard: &Heard,
    ) -> (usize, f32) {
        let plainly = |queue: &mut Self, mix: &mut [f32]| {
            queue.chain.rest(shape);
            let (written, peak) = queue.take_into(mix, shape.gain(), speed, heard);
            (written, peak * shape.loudness)
        };
        let chained = !shape.is_plain() || self.chain.changes(shape);
        if !chained && self.chain.held() == 0 && self.chain.is_settled() {
            return plainly(self, mix);
        }
        if chained || !self.chain.is_settled() {
            return self.chain_into(mix, shape, speed, heard);
        }
        // It does nothing any more: the sound goes on without it, once what
        // it holds is heard.
        self.chain.let_go();
        let held = self.chain.add_into(mix);
        let rest = &mut mix[held * SOURCE_CHANNELS..];
        if rest.is_empty() {
            return (held, 0.0);
        }
        let (written, peak) = plainly(self, rest);
        (held + written, peak)
    }

    /// As `play_into`, through the chain.
    fn chain_into(
        &mut self,
        mix: &mut [f32],
        shape: &Shape,
        speed: f64,
        heard: &Heard,
    ) -> (usize, f32) {
        let mut block = std::mem::take(&mut self.block);
        let mut peak = 0.0f32;
        let mut written = 0;
        while written < mix.len() {
            let left = (mix.len() - written) / SOURCE_CHANNELS;
            let wanted = &mut block[..self.chain.wants(left) * SOURCE_CHANNELS];
            wanted.fill(0.0);
            let from = self.next_pts().unwrap_or(self.held_to);
            let (taken, _) = self.take_into(wanted, 1.0, speed, heard);
            // At its end, the stretch plays on a little past it.
            let to = from + self.chain_seconds(taken);
            self.held_to = self.next_pts().unwrap_or(to);
            peak = (self.chain)
                .feed(&wanted[..taken * SOURCE_CHANNELS], shape)
                .max(peak);
            if taken == 0 && self.coming != Coming::More {
                self.chain.finish();
            }
            let ready = self.chain.add_into(&mut mix[written..]);
            written += ready * SOURCE_CHANNELS;
            if taken == 0 && ready == 0 {
                break;
            }
        }
        self.block = block;
        (written / SOURCE_CHANNELS, peak)
    }

    /// Add what's next of what's queued into `mix` at `gain` and `speed`,
    /// `heard` keeping it: how many frames it added, and the loudest sample.
    fn take_into(&mut self, mix: &mut [f32], gain: f32, speed: f64, heard: &Heard) -> (usize, f32) {
        // Once a stretch has some, it plays on through it, at its own speed
        // too, so what it holds is heard.
        if speed != 1.0 || self.stretch.is_active() || self.next_speed(speed) != speed {
            self.stretch_into(mix, gain, speed, heard)
        } else {
            self.copy_into(mix, gain, heard)
        }
    }

    /// Add what's next into `mix` (interleaved stereo) at `gain`, as it
    /// is, `heard` keeping it; how many frames it added, and the loudest
    /// sample.
    fn copy_into(&mut self, mix: &mut [f32], gain: f32, heard: &Heard) -> (usize, f32) {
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
            heard.keep(src);
            chunk.pos += n;
            written += n;
            self.buffered_frames -= n;
        }
        self.pace.played(self.seconds(written), 1.0);
        (written, peak)
    }

    /// As `copy_into`, but at `speed`, through the stretch.
    fn stretch_into(
        &mut self,
        mix: &mut [f32],
        gain: f32,
        speed: f64,
        heard: &Heard,
    ) -> (usize, f32) {
        let frames = mix.len() / SOURCE_CHANNELS;
        let mut peak = 0.0f32;
        let mut written = 0;
        while written < frames {
            if self.stretch.ready().is_empty() && !self.next_window(self.next_speed(speed)) {
                break;
            }
            let ready = self.stretch.ready();
            let n = (ready.len() / SOURCE_CHANNELS).min(frames - written);
            let dst = &mut mix[written * SOURCE_CHANNELS..(written + n) * SOURCE_CHANNELS];
            let ready = &ready[..n * SOURCE_CHANNELS];
            peak = add(dst, ready, gain).max(peak);
            heard.keep(ready);
            self.stretch.take(n);
            self.pace
                .played(self.seconds(n), self.stretch.ready_speed());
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
            if self.coming != Coming::More && self.stretch.wants() > 0 {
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
    /// Whether its pauses are skipped, as the effects that are on say.
    skips_silence: AtomicBool,
}

/// A decoder thread that can be woken to check for new work.
pub trait Rung: Send + Sync {
    /// Wakes the thread.
    ///
    /// The mixer calls this on the real-time thread of the output, so it must
    /// not wait for a lock, and must not allocate or free memory.
    fn ring(&self);
}

/// For a source that no other ran into: more seeks than there can be.
const NOT_RUN_INTO: u64 = u64::MAX;

/// The connection of one player to a mixer.
pub struct AudioSource {
    /// The decoded audio, at the sample rate of the mixer.
    queue: Mutex<AudioQueue>,
    /// What it holds, said each time it changes.
    published: Published,
    /// What it tells a test: in one, each change to what's queued.
    hooks: SourceHooked,
    /// The serial of the latest seek of the player.
    serial: Arc<AtomicU64>,
    /// The clock of the player.
    clock: Arc<Clock>,
    /// Its decoder, rung as its sound starts to play.
    decoder: OnceLock<Arc<dyn Rung>>,
    /// Whether it plays (`set_playing`).
    playing: AtomicBool,
    /// The volume of the player (`set_volume`).
    volume: AtomicF32,
    /// Whether the sound of the player is muted.
    muted: AtomicBool,
    /// The loudness of the sound in LUFS, or NaN while it isn't known.
    loudness: AtomicF32,
    /// The playback speed, 1 as made.
    speed: AtomicF32,
    /// How many seconds after the picture it's heard (`set_delay`): the
    /// picture follows the clock, which runs ahead of the sound by this.
    delay: AtomicF32,
    /// The peak level of the last mix, after the volume.
    peak: AtomicF32,
    /// The sound played last, before the volume, for the spectrum.
    heard: Heard,
    /// Whether it plays on another device (`set_elsewhere`), which controls
    /// the clock then: the mixer drops the audio queued as that passes it.
    elsewhere: AtomicBool,
    /// The serial that the previous source had when it ended, if the mixer
    /// started this one then, or else `NOT_RUN_INTO`.
    previous_serial: AtomicU64,
    /// It doesn't play, so the output will have played all it was given of it.
    rested: AtomicBool,
    /// It was run into in this mix, after the one before it ran out, and
    /// mixed from there: not again from the start.
    run_into_now: AtomicBool,
}

impl AudioSource {
    /// Creates a source that does not play yet.
    ///
    /// `serial` is the number of the latest seek, which the player shares with
    /// the source. `sample_rate` is the rate of the mixer in Hz, and `volume`
    /// is from 0 to [`effects::MAX_VOLUME`].
    pub fn new(clock: Arc<Clock>, serial: Arc<AtomicU64>, sample_rate: u32, volume: f32) -> Self {
        Self {
            queue: Mutex::new(AudioQueue::new(sample_rate)),
            published: Published {
                serial: AtomicU64::new(0),
                seconds: AtomicU64::new(0.0_f64.to_bits()),
                rate: AtomicU32::new(sample_rate),
                skips_silence: AtomicBool::new(false),
            },
            hooks: SourceHooked::default(),
            serial,
            clock,
            decoder: OnceLock::new(),
            playing: AtomicBool::new(false),
            volume: AtomicF32::new(volume),
            muted: AtomicBool::new(false),
            loudness: AtomicF32::new(f32::NAN),
            speed: AtomicF32::new(1.0),
            delay: AtomicF32::new(0.0),
            peak: AtomicF32::new(0.0),
            heard: Heard::default(),
            elsewhere: AtomicBool::new(false),
            previous_serial: AtomicU64::new(NOT_RUN_INTO),
            rested: AtomicBool::new(false),
            run_into_now: AtomicBool::new(false),
        }
    }

    /// Sets the decoder to wake when the sound starts to play.
    pub fn ringing(self, decoder: Arc<dyn Rung>) -> Self {
        Self {
            decoder: OnceLock::from(decoder),
            ..self
        }
    }

    /// Starts or stops the sound. A start also wakes the decoder.
    ///
    /// This does not wake an output that sleeps. Use [`Mixer::set_playing`]
    /// for a source that is in a mixer.
    pub fn set_playing(&self, playing: bool) {
        self.playing.store(playing, Ordering::Relaxed);
        if playing && let Some(decoder) = self.decoder.get() {
            decoder.ring();
        }
    }

    /// Returns the serial that the previous source had when it ended, if the
    /// mixer started this source for that reason. Otherwise returns `None`.
    ///
    /// The sound then plays, although the player of this source still waits.
    pub fn previous_serial(&self) -> Option<u64> {
        let serial = self.previous_serial.load(Ordering::Acquire);
        (serial != NOT_RUN_INTO).then_some(serial)
    }

    /// Returns `true` if the sound plays.
    pub fn is_playing(&self) -> bool {
        self.playing.load(Ordering::Relaxed)
    }

    /// Sets the volume, from 0 to [`effects::MAX_VOLUME`]. Above 1, a limiter
    /// keeps the sound within full scale.
    pub fn set_volume(&self, volume: f32) {
        self.volume.store(volume);
    }

    /// Mutes or unmutes the sound. The volume stays as it is.
    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, Ordering::Relaxed);
    }

    /// Returns the volume, or 0 if the source is muted.
    pub fn gain(&self) -> f32 {
        if self.muted.load(Ordering::Relaxed) {
            0.0
        } else {
            self.volume.load()
        }
    }

    /// Returns the playback speed. 1 is the normal speed.
    pub fn speed(&self) -> f32 {
        self.speed.load()
    }

    /// Sets the playback speed. 1 is the normal speed.
    pub fn set_speed(&self, speed: f32) {
        self.speed.store(speed);
    }

    /// Returns the peak level of the last mix, for the level meter. It includes
    /// the volume.
    pub fn peak(&self) -> f32 {
        self.peak.load()
    }

    /// Returns the sound that was played last, before any volume is applied.
    /// The spectrum display uses it.
    pub fn heard(&self) -> &Heard {
        &self.heard
    }

    /// Returns the effects that are on.
    pub fn effects(&self) -> Effects {
        self.queue.lock().effects
    }

    /// Sets the effects that are on.
    ///
    /// Night mode is heard at once, and a pause is skipped from now on. The
    /// dialogue boost is heard with the next decoded sound, after what is
    /// queued.
    pub fn set_effects(&self, effects: Effects) {
        let mut queue = self.queue.lock();
        queue.effects = effects;
        let skips = effects.skip_silence;
        self.published.skips_silence.store(skips, Ordering::Relaxed);
    }

    /// Returns `true` if [`Effects::skip_silence`] is on. The call takes no
    /// lock.
    pub fn skips_silence(&self) -> bool {
        self.published.skips_silence.load(Ordering::Relaxed)
    }

    /// Returns the loudness of the sound in LUFS, or `None` if it is not known.
    pub fn loudness(&self) -> Option<f32> {
        Some(self.loudness.load()).filter(|loudness| !loudness.is_nan())
    }

    /// Sets the loudness of the sound in LUFS, or `None` if it is not known.
    ///
    /// If [`Effects::same_loudness`] is on, the sound gets a gain that makes it
    /// as loud as other files. If it plays already, it gets there in half a
    /// second.
    pub fn set_loudness(&self, loudness: Option<f32>) {
        self.loudness.store(loudness.unwrap_or(f32::NAN));
    }

    /// Returns the sample rate that the decoder must use, in Hz.
    ///
    /// This is the rate of the mixer after the last change of the queue. The
    /// call takes no lock.
    pub fn sample_rate(&self) -> u32 {
        self.published.rate.load(Ordering::Relaxed)
    }

    /// Returns the serial of the queued audio, and how many seconds of it were
    /// not heard yet.
    ///
    /// The values are those after the last change of the queue. The call takes
    /// no lock.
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
        self.hooks.published();
    }

    /// As `publish`, for a change its decoder or player made, not the
    /// mixer: a test waiting for it is woken.
    fn changed(&self, queue: &AudioQueue) {
        self.publish(queue);
        self.bound_clock(queue);
        changed();
    }

    /// Have the clock run no further than the sound `queue`, its own, has,
    /// while more is to come and it's heard here. Past its sound's end, the
    /// picture may play on.
    fn bound_clock(&self, queue: &AudioQueue) {
        let bound = queue.coming == Coming::More && !self.elsewhere.load(Ordering::Relaxed);
        let until = queue.until.filter(|_| bound);
        let delay = f64::from(self.delay.load());
        self.clock.run_until(until.map(|until| until + delay));
    }

    /// Returns how many seconds after the picture the sound is heard. A
    /// negative value means before the picture.
    pub fn delay(&self) -> f32 {
        self.delay.load()
    }

    /// Sets how many seconds after the picture the sound is heard. A negative
    /// `delay` means before the picture.
    pub fn set_delay(&self, delay: f32) {
        self.delay.store(delay);
        self.bound_clock(&self.queue.lock());
    }

    /// Sets whether the sound plays on another device, which then controls the
    /// clock.
    pub fn set_elsewhere(&self, elsewhere: bool) {
        self.elsewhere.store(elsewhere, Ordering::Relaxed);
        self.bound_clock(&self.queue.lock());
    }

    /// Skips the sound that belongs to pictures before `time`, in seconds.
    ///
    /// Call this after a frame step moved the clock without a seek. It applies
    /// to the audio that is queued now and to audio that is queued later. It
    /// does nothing if the queued audio does not belong to the latest seek.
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

    /// Adds `chunk` to the queue, and frees some chunks that were already
    /// played.
    ///
    /// If the mixer changed its sample rate after the chunk was decoded, the
    /// chunk is converted first. The queue is not locked during the
    /// conversion.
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

    /// Reports that no more audio comes for the seek `serial` for now.
    ///
    /// The queued audio then plays to its end, at any speed. This does nothing
    /// if the queue belongs to another seek.
    pub fn end(&self, serial: u64) {
        let mut queue = self.queue.lock();
        if queue.serial == serial {
            if queue.coming == Coming::More {
                queue.coming = Coming::NoneForNow;
            }
            self.changed(&queue);
        }
    }

    /// Reports that all audio of the file is queued for the seek `serial`.
    ///
    /// The queued audio plays to its end, and then the source that this one
    /// runs into plays ([`Mixer::run_into`]). This does nothing if the queue
    /// belongs to another seek.
    pub fn finish(&self, serial: u64) {
        let mut queue = self.queue.lock();
        if queue.serial == serial {
            queue.coming = Coming::NoneForGood;
            self.changed(&queue);
        }
    }

    /// Drops the queued audio and starts an empty queue for the seek `serial`.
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

/// A source in a mixer.
struct Slot {
    source: Arc<AudioSource>,
    /// The source it runs into (`Mixer::run_into`).
    then: Option<Arc<AudioSource>>,
}

/// Adds up the sound of all players of one output.
///
/// The UI thread, the decoder threads and the audio callback share it.
pub struct Mixer {
    sample_rate: AtomicU32,
    sources: Mutex<Vec<Slot>>,
    /// What it tells a test, and asks of it: how long it reaches for a
    /// lock, and whether an output with nothing to hear it sleeps.
    hooks: MixerHooked,
    /// The time it keeps playing nowhere by, as its players do.
    time: Time,
    /// Rung as a player starts playing into it or joins it, or the output
    /// mixing it stops, for an output with nothing to hear it, which
    /// sleeps while nothing plays (`sleep_till_played`).
    rung: Mutex<bool>,
    ringing: Condvar,
}

impl Mixer {
    /// Creates a mixer without sources.
    ///
    /// `sample_rate` is in Hz. Without an audio device, the mixer keeps time
    /// with the clock of the system.
    pub fn new(sample_rate: u32) -> Arc<Self> {
        Self::on(sample_rate, Time::System)
    }

    /// Creates a mixer that keeps time with `time` while there is no audio
    /// device.
    ///
    /// `sample_rate` is the same as for [`new`](Self::new).
    pub fn on(sample_rate: u32, time: Time) -> Arc<Self> {
        Arc::new(Self {
            sample_rate: AtomicU32::new(sample_rate),
            sources: Mutex::new(Vec::with_capacity(SOURCES)),
            hooks: MixerHooked::default(),
            time,
            rung: Mutex::new(false),
            ringing: Condvar::new(),
        })
    }

    /// Starts or stops `source`, which must be in this mixer.
    ///
    /// A start also wakes the decoder, and an output without a device that
    /// sleeps because nothing played.
    pub fn set_playing(&self, source: &AudioSource, playing: bool) {
        source.set_playing(playing);
        if playing {
            self.ring();
        }
    }

    /// Wakes an output without a device that waits in
    /// [`sleep_till_played`](Self::sleep_till_played), so that it checks
    /// again.
    pub fn ring(&self) {
        *self.rung.lock() = true;
        self.ringing.notify_all();
    }

    /// Whether a player plays into it, here or as a cast plays it.
    fn plays(&self) -> bool {
        (self.sources.lock().iter()).any(|slot| slot.source.playing.load(Ordering::Relaxed))
    }

    /// Sleeps until a source plays or `stop` is `true`, and returns whether it
    /// slept.
    ///
    /// An output without a device calls this, because it has nothing to do
    /// while nothing plays. After you set `stop`, call [`ring`](Self::ring) to
    /// wake the thread.
    pub fn sleep_till_played(&self, stop: &AtomicBool) -> bool {
        let mut rung = self.rung.lock();
        *rung = false;
        let mut slept = false;
        // Rung once it's told, which it looks at holding the bell, so a
        // ring after it looked waits till it sleeps.
        while !stop.load(Ordering::Relaxed) && !self.plays() {
            self.hooks.sleeping(true);
            slept = true;
            while !*rung {
                self.ringing.wait(&mut rung);
            }
            *rung = false;
        }
        self.hooks.sleeping(false);
        slept
    }

    /// How long it tries for a lock another thread has before going on
    /// without it: `LOCK_REACH`, but where a test says.
    fn reach(&self) -> Option<Duration> {
        self.hooks.reach()
    }

    /// Gives the mixing to a test, and returns `true`, if the mixer uses a
    /// time that a test moves.
    ///
    /// The output must then not start a thread, because the test mixes when it
    /// moves the time. This always returns `false` in the app.
    pub fn hand_to_test(&self) -> bool {
        self.hooks.driving(&self.time)
    }

    /// Ends the mixing by a test, because the output stopped. Does nothing in
    /// the app.
    pub fn let_go_by_test(&self) {
        self.hooks.let_go();
    }

    /// Returns the time that the mixer uses while there is no audio device.
    pub fn time(&self) -> &Time {
        &self.time
    }

    /// Returns the sample rate in Hz. Decoders must resample to it.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate.load(Ordering::Acquire)
    }

    /// Changes the sample rate to `rate`, in Hz, and converts the queued audio
    /// of all sources.
    pub fn set_sample_rate(&self, rate: u32) {
        self.sample_rate.store(rate, Ordering::Release);
        // Converted with the list let go, which the mixer needs.
        let sources: Vec<_> = (self.sources.lock().iter())
            .map(|slot| slot.source.clone())
            .collect();
        for source in sources {
            source.set_rate(rate);
        }
    }

    /// Adds `source` to the mixer.
    ///
    /// The queued audio is converted to the sample rate of this mixer, because
    /// the source can come from another one.
    pub fn add_source(&self, source: Arc<AudioSource>) {
        loop {
            // Converted before it is mixed in, holding nothing up.
            let rate = self.sample_rate();
            source.set_rate(rate);
            let mut sources = self.sources.lock();
            // A change of rate meanwhile would have passed it by.
            if self.sample_rate() == rate {
                sources.push(Slot { source, then: None });
                drop(sources);
                // It may play already.
                self.ring();
                return;
            }
        }
    }

    /// Removes `source` from the mixer, and returns the source that it runs
    /// into, if there is one. Does nothing if the mixer does not have it.
    pub fn remove_source(&self, source: &Arc<AudioSource>) -> Option<Arc<AudioSource>> {
        let removed = {
            let mut sources = self.sources.lock();
            let at = (sources.iter()).position(|slot| Arc::ptr_eq(&slot.source, source));
            at.map(|at| sources.remove(at))
        };
        removed?.then
    }

    /// Sets the source of the next file, `next`, which starts without a gap
    /// when the sound of the file of `source` ends. `None` sets none.
    ///
    /// `next` must be in this mixer. It must not play yet, and it must have
    /// audio in its queue by then. Does nothing if the mixer does not have
    /// `source`.
    pub fn run_into(&self, source: &Arc<AudioSource>, next: Option<Arc<AudioSource>>) {
        let before = {
            let mut sources = self.sources.lock();
            (sources.iter_mut())
                .find(|slot| Arc::ptr_eq(&slot.source, source))
                .map(|slot| std::mem::replace(&mut slot.then, next))
        };
        drop(before);
    }

    /// Returns the number of sources, for tests and the telemetry window.
    #[cfg(any(test, feature = "testing", debug_assertions))]
    pub fn source_count(&self) -> usize {
        self.sources.lock().len()
    }

    /// Fills `mix` with the sum of all sources that play.
    ///
    /// `mix` holds interleaved stereo samples, and its old content is
    /// replaced. The samples are heard `latency` seconds after `now`. The
    /// mixer uses this to move the clock of each player to the position that
    /// is heard.
    pub fn mix(&self, mix: &mut [f32], latency: f64, now: Instant) {
        mix.fill(0.0);

        let Some(sources) = within_reach(&self.sources, self.reach()) else {
            return;
        };
        for Slot { source, then } in sources.iter() {
            // Run into by the one before it, and mixed from where that ran
            // out.
            if source.run_into_now.load(Ordering::Relaxed) {
                continue;
            }
            if !source.playing.load(Ordering::Relaxed) {
                source.peak.store(0.0);
                source.rested.store(true, Ordering::Relaxed);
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
            let speed = f64::from(source.speed.load());
            if source.elsewhere.load(Ordering::Relaxed) {
                if let Some(now) = source.clock.try_now() {
                    queue.skip_to(now - delay);
                    source.publish(queue);
                }
                source.clock.try_set_pace(speed);
                source.rested.store(true, Ordering::Relaxed);
                source.peak.store(0.0);
                continue;
            }
            if source.rested.swap(false, Ordering::Relaxed) {
                queue.pace.clear();
            }
            // What we write now is heard `latency` seconds from now, and now
            // what was written as long ago is. It goes with the picture `delay`
            // seconds later.
            let hears = queue.heard_before(latency, speed);
            source.heard.heard_in(latency, queue.rate);
            let written = play(source, queue, mix);
            match hears {
                Some(pts) => {
                    let speed = queue.speed_before(written, latency, speed);
                    source.clock.sync(pts + delay, speed, now);
                }
                // The picture goes on without sound.
                None => source.clock.try_set_pace(speed),
            }
            // Its file's sound ran out partway through: what it runs into
            // is heard from there. Or right at the end, nothing left: what
            // it runs into is heard from the next mix on, run into now, as
            // its player, which sees it ran out, may stop it before then.
            let ran_out = written < mix.len() / SOURCE_CHANNELS || queue.buffered_seconds() == 0.0;
            if ran_out
                && queue.coming == Coming::NoneForGood
                && let Some(next) = then
            {
                let rest = &mut mix[written * SOURCE_CHANNELS..];
                run_on(next, queue, rest, self.reach());
            }
        }
        for Slot { source, .. } in sources.iter() {
            source.run_into_now.store(false, Ordering::Relaxed);
        }
    }
}

/// Add what `source` has queued (`queue`) into `mix` at its volume and its
/// speed: how many frames it added.
fn play(source: &AudioSource, queue: &mut AudioQueue, mix: &mut [f32]) -> usize {
    let gain = source.gain();
    let speed = f64::from(source.speed.load());
    queue.loudness = source.loudness();
    let shape = queue.shape(gain);
    let (written, peak) = queue.play_into(mix, &shape, speed, &source.heard);
    source.publish(queue);
    let level = peak * gain;
    // Through the limiter, it's no louder than full.
    let limited = gain > 1.0 || !shape.is_plain();
    source
        .peak
        .store(if limited { level.min(1.0) } else { level });
    written
}

/// A file's sound (`ended`) ran out as far into the mix as `rest` starts:
/// what it runs into, `next`, waiting, is heard from there, through the same
/// effects with no break, and plays from then on. Not one that plays already,
/// nor one with nothing queued yet. Its lock is tried for `reach`.
fn run_on(next: &AudioSource, ended: &mut AudioQueue, rest: &mut [f32], reach: Option<Duration>) {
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
    if queue.rate == ended.rate {
        std::mem::swap(&mut queue.chain, &mut ended.chain);
        queue.chain.start_next_file();
    }
    next.previous_serial.store(ended.serial, Ordering::Release);
    next.run_into_now.store(true, Ordering::Relaxed);
    next.set_playing(true);
    play(next, queue, rest);
}

/// The hooks an audio source calls: none, but in a test.
#[cfg(not(any(test, feature = "testing")))]
type SourceHooked = Unhooked;
#[cfg(any(test, feature = "testing"))]
use hooks::SourceHooked;

/// The hooks a mixer calls: none, but in a test.
#[cfg(not(any(test, feature = "testing")))]
type MixerHooked = Unhooked;
#[cfg(any(test, feature = "testing"))]
use hooks::MixerHooked;

impl SourceHooks for Unhooked {}

impl MixerHooks for Unhooked {}

/// What an audio source tells a test.
trait SourceHooks {
    /// What's queued changed, and it said what it holds now.
    fn published(&self) {}
}

/// What a mixer tells a test, and asks of it.
trait MixerHooks {
    /// How long it tries for a lock another thread has before going on
    /// without it: `LOCK_REACH`.
    fn reach(&self) -> Option<Duration> {
        Some(LOCK_REACH)
    }

    /// An output with nothing to hear it falls asleep, as nothing plays,
    /// or wakes.
    fn sleeping(&self, _asleep: bool) {}

    /// Whether a test mixes it on `time` from now on, in place of an
    /// output's thread: no.
    fn driving(&self, _time: &Time) -> bool {
        false
    }

    /// The output a test mixed it for stopped.
    fn let_go(&self) {}
}

#[cfg(any(test, feature = "testing"))]
#[path = "tests/audio_hooks.rs"]
pub mod hooks;

#[cfg(test)]
#[path = "tests/audio.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/audio_properties.rs"]
mod properties;
