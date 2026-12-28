//! The chain, which the sound of one player goes through.

use crate::CHANNELS;
use crate::compressor::Compressor;
use crate::limiter::Limiter;
use crate::ramp::Ramp;

/// The largest number of frames for one call of [`Chain::feed`].
pub const MAX_FEED: usize = 256;

/// How long a change of the volume takes, in seconds.
const VOLUME_RAMP: f64 = 0.02;
/// The loudest sample taken in. A louder one is from a broken file.
const LOUDEST: f32 = 64.0;

/// How a [`Chain`] changes the sound that it takes in. By default, not at all.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// The volume. 1 is the volume of the file.
    pub volume: f32,
    /// Whether loud parts are quieter, and quiet parts louder.
    pub night_mode: bool,
    /// Whether the sound can already be past full scale, as after a
    /// [`DialogueBoost`](crate::DialogueBoost). It is then limited at any
    /// volume.
    pub too_loud: bool,
}

impl Default for Shape {
    fn default() -> Self {
        Self {
            volume: 1.0,
            night_mode: false,
            too_loud: false,
        }
    }
}

impl Shape {
    /// Returns `true` if the sound needs no chain, because at most its volume
    /// changes, and that not above 1.
    pub fn is_plain(&self) -> bool {
        self.volume <= 1.0 && !self.night_mode && !self.too_loud
    }
}

/// The effects for the sound of one player, and the sound that they hold.
///
/// To use it, repeat these steps:
///
/// 1. Give it as many frames as [`wants`](Self::wants) returns, with
///    [`feed`](Self::feed).
/// 2. Take the sound that is ready with [`add_into`](Self::add_into).
///
/// Call [`finish`](Self::finish) when no more sound comes.
///
/// If no effect is on, the sound does not need the chain. To take the chain
/// out of the sound without a click, continue to feed it with all effects off
/// until [`is_settled`](Self::is_settled) returns `true`. Then call
/// [`let_go`](Self::let_go), take the rest of the sound, and call
/// [`rest`](Self::rest).
pub struct Chain {
    /// The sound taken in and not yet returned, in a ring of frames.
    held: Vec<[f32; CHANNELS]>,
    /// Where the first frame of it is, how many frames it is, and how many
    /// of them are ready to return.
    first: usize,
    count: usize,
    ready: usize,
    /// Nothing played through it yet, or since a seek: what it's told is so
    /// from the first frame on.
    starts: bool,
    volume: Ramp,
    volume_ramp: usize,
    night: Compressor,
    limiter: Limiter,
}

impl Chain {
    /// Creates a chain for sound with this sample rate in Hz. It allocates all
    /// the memory that it needs.
    pub fn new(rate: u32) -> Self {
        let limiter = Limiter::new(rate);
        Self {
            held: vec![[0.0; CHANNELS]; limiter.look_ahead() + 2 * MAX_FEED],
            first: 0,
            count: 0,
            ready: 0,
            starts: true,
            volume: Ramp::new(1.0),
            volume_ramp: (f64::from(rate) * VOLUME_RAMP) as usize,
            night: Compressor::new(rate),
            limiter,
        }
    }

    /// Returns the number of frames that the chain took and did not return
    /// yet.
    pub fn held(&self) -> usize {
        self.count
    }

    /// Returns the number of [`held`](Self::held) frames that are ready. The
    /// others wait for the sound after them, or for [`finish`](Self::finish).
    pub fn ready(&self) -> usize {
        self.ready
    }

    /// Removes all sound from the chain, for example after a seek.
    pub fn reset(&mut self) {
        (self.first, self.count, self.ready) = (0, 0, 0);
        self.starts = true;
        self.night.reset();
        self.limiter.reset();
    }

    /// Tells the chain that sound plays at `volume` without it.
    ///
    /// If the sound goes through the chain next, the volume goes on from
    /// there.
    pub fn rest(&mut self, volume: f32) {
        self.volume = Ramp::new(volume);
        self.starts = false;
    }

    /// Returns how many frames to feed so that `frames` frames are ready.
    ///
    /// It is at most [`MAX_FEED`], so it can take several calls of
    /// [`feed`](Self::feed).
    pub fn wants(&self, frames: usize) -> usize {
        (frames + self.limiter.look_ahead())
            .saturating_sub(self.count)
            .min(MAX_FEED)
    }

    /// Takes in the next frames of the sound.
    ///
    /// `shape` says how to change it from now on. The sound gets there in a few
    /// milliseconds, or in a tenth of a second for an effect. Unless `shape` is
    /// plain ([`Shape::is_plain`]), no sample that the chain returns is past
    /// full scale. If it is, the limiter opens slowly, and then lets the sound
    /// through as it is.
    ///
    /// The method returns the loudest sample, with the effects but before the
    /// volume applies.
    ///
    /// # Panics
    ///
    /// Panics if there are more than [`MAX_FEED`] frames, or if the chain has
    /// no room for them because too few frames were taken out.
    pub fn feed(&mut self, sound: &[f32], shape: &Shape) -> f32 {
        let (frames, _) = sound.as_chunks::<CHANNELS>();
        assert!(frames.len() <= MAX_FEED, "{} frames", frames.len());
        assert!(self.count + frames.len() <= self.held.len(), "no room");
        let starts = std::mem::take(&mut self.starts);
        self.volume
            .go_to(shape.volume, if starts { 0 } else { self.volume_ramp });
        self.night.turn(shape.night_mode, starts);
        let compresses = !self.night.is_off();
        // On the way back to plain, too.
        let limits = !shape.is_plain() || compresses || !self.volume.is_settled();
        let mut loudest = 0.0f32;
        for frame in frames {
            let mut frame = frame.map(sane);
            if compresses {
                let gain = self.night.next(frame);
                frame = frame.map(|sample| sample * gain);
            }
            let volume = self.volume.next();
            let peak = frame[0].abs().max(frame[1].abs());
            loudest = loudest.max(peak);
            let at = self.place(self.count);
            self.held[at] = frame.map(|sample| sample * volume);
            self.count += 1;
            let gain = self.limiter.next(needed(peak * volume, limits));
            if self.count - self.ready > self.limiter.look_ahead() {
                self.make_ready(gain, limits);
            }
        }
        loudest
    }

    /// Makes all sound ready that the chain holds, because no more comes.
    ///
    /// More sound can still follow, for example the sound of the next file.
    pub fn finish(&mut self) {
        let waiting = self.count - self.ready;
        if waiting == 0 {
            return;
        }
        // The gain of a frame is known `look_ahead` after it, as ever, with
        // nothing loud after the last.
        for _ in waiting..self.limiter.look_ahead() {
            self.limiter.next(1.0);
        }
        for _ in 0..waiting {
            let gain = self.limiter.next(1.0);
            self.make_ready(gain, false);
        }
    }

    /// Returns `true` if the chain returns the sound as it is, but for a
    /// volume of at most 1.
    pub fn is_settled(&self) -> bool {
        self.volume.is_settled()
            && self.volume.target() <= 1.0
            && self.night.is_off()
            && self.limiter.is_open()
    }

    /// Makes all sound ready that the chain holds, to go on without the
    /// chain.
    ///
    /// Call it only while [`is_settled`](Self::is_settled) is `true`.
    /// Otherwise the volume can jump.
    pub fn let_go(&mut self) {
        self.ready = self.count;
    }

    /// Adds the sound that is ready into `mix`, as much as fits, and returns
    /// the number of frames.
    pub fn add_into(&mut self, mix: &mut [f32]) -> usize {
        let (mix, _) = mix.as_chunks_mut::<CHANNELS>();
        let frames = self.ready.min(mix.len());
        for (index, into) in mix[..frames].iter_mut().enumerate() {
            let frame = self.held[self.place(index)];
            for (into, sample) in into.iter_mut().zip(frame) {
                *into += sample;
            }
        }
        self.first = self.place(frames);
        self.count -= frames;
        self.ready -= frames;
        frames
    }

    /// Where the frame `index` after the first one held is.
    fn place(&self, index: usize) -> usize {
        let at = self.first + index;
        if at < self.held.len() {
            at
        } else {
            at - self.held.len()
        }
    }

    /// The first frame that waits is heard at `gain`.
    fn make_ready(&mut self, gain: f32, limits: bool) {
        let at = self.place(self.ready);
        self.ready += 1;
        if limits || gain < 1.0 {
            // Rounded, it can be just past full scale.
            self.held[at] = self.held[at].map(|sample| (sample * gain).clamp(-1.0, 1.0));
        }
    }
}

/// The gain that a frame with this `peak` needs, if it's limited.
fn needed(peak: f32, limits: bool) -> f32 {
    if limits && peak > 1.0 {
        1.0 / peak
    } else {
        1.0
    }
}

/// `sample`, or what's nearest that sound can be: a broken file has some that
/// aren't numbers, or are far too loud.
fn sane(sample: f32) -> f32 {
    if sample.is_nan() {
        0.0
    } else {
        sample.clamp(-LOUDEST, LOUDEST)
    }
}

#[cfg(test)]
#[path = "tests/chain.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/chain_properties.rs"]
mod properties;
