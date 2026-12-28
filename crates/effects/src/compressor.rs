//! Night mode: loud parts get quieter, and quiet parts louder.
//!
//! The compressor hears how loud the sound is, evened out over a moment. It
//! turns what is above a threshold down by a ratio, and then all of it up. The
//! gain falls fast and rises slowly, so that the sound does not pump.

use crate::CHANNELS;
use crate::ramp::Ramp;

/// The level from which on sound is turned down, in decibels of full scale.
const THRESHOLD: f32 = -34.0;
/// Of what's over the threshold, how much stays.
const RATIO: f32 = 1.0 / 4.0;
/// How far all of it is turned up, in decibels.
const MAKE_UP: f32 = 12.0;
/// How long the sound's level is evened out over, in seconds.
const LEVEL: f64 = 0.02;
/// How long the gain takes most of the way down, and up again, in seconds.
const ATTACK: f64 = 0.005;
const RELEASE: f64 = 0.4;
/// How long it takes to turn on or off, in seconds.
const TURN: f64 = 0.1;
/// The gain is worked out anew every so many frames, and goes there evenly.
const STEP: usize = 16;
/// The lowest and the highest level told apart, as power: silence has none in
/// decibels, and samples far past full scale none in numbers.
const LOWEST: f32 = 1e-10;
const HIGHEST: f32 = 1e10;

pub(crate) struct Compressor {
    /// How much of its gain applies, from 0, off, to 1.
    on: Ramp,
    turn: usize,
    /// The sound's level, as power.
    level: f32,
    /// The gain, in decibels, and as a factor on its way there.
    decibels: f32,
    gain: Ramp,
    /// The frames until the gain is worked out anew.
    left: usize,
    /// How far a frame moves the level, and a step the gain, down and up.
    follow: f32,
    attack: f32,
    release: f32,
}

impl Compressor {
    pub(crate) fn new(rate: u32) -> Self {
        let rate = f64::from(rate);
        let part = |frames: f64, seconds: f64| (1.0 - (-frames / (rate * seconds)).exp()) as f32;
        Self {
            on: Ramp::new(0.0),
            turn: (rate * TURN) as usize,
            level: 0.0,
            decibels: 0.0,
            gain: Ramp::new(1.0),
            left: 0,
            follow: part(1.0, LEVEL),
            attack: part(STEP as f64, ATTACK),
            release: part(STEP as f64, RELEASE),
        }
    }

    /// Turn it on or off, gently, or at once where the sound `starts`.
    pub(crate) fn turn(&mut self, on: bool, starts: bool) {
        if on && self.is_off() {
            // What it heard when it was on last is long gone.
            self.reset();
        }
        self.on
            .go_to(f32::from(u8::from(on)), if starts { 0 } else { self.turn });
    }

    /// Forget the sound it heard.
    pub(crate) fn reset(&mut self) {
        self.level = 0.0;
        self.decibels = 0.0;
        self.gain = Ramp::new(1.0);
        self.left = 0;
    }

    /// Whether it changes nothing.
    pub(crate) fn is_off(&self) -> bool {
        self.on.is_settled() && self.on.target() == 0.0
    }

    /// The gain of the next frame.
    pub(crate) fn next<const N: usize>(&mut self, frame: [f32; N]) -> f32 {
        // As loud as a stereo mix of it, where all of it is heard from two.
        let power: f32 = frame.iter().map(|sample| sample * sample).sum();
        let power = power / N.min(CHANNELS) as f32;
        let power = power.min(HIGHEST);
        self.level += (power - self.level) * self.follow;
        if self.left == 0 {
            self.left = STEP;
            let wanted = gain_at(self.level);
            let part = if wanted < self.decibels {
                self.attack
            } else {
                self.release
            };
            self.decibels += (wanted - self.decibels) * part;
            self.gain.go_to(factor(self.decibels), STEP);
        }
        self.left -= 1;
        1.0 + (self.gain.next() - 1.0) * self.on.next()
    }
}

/// The gain for sound at `level`, as power, in decibels.
fn gain_at(level: f32) -> f32 {
    let decibels = 10.0 * level.max(LOWEST).log10();
    let over = (decibels - THRESHOLD).max(0.0);
    MAKE_UP - over * (1.0 - RATIO)
}

/// The factor that is `decibels`.
fn factor(decibels: f32) -> f32 {
    10.0f32.powf(decibels / 20.0)
}

#[cfg(test)]
#[path = "tests/compressor.rs"]
mod tests;
