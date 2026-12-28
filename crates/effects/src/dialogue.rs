//! Dialogue boost: more of the center channel in the mix.

use crate::ramp::Ramp;

/// How much of the center the boost adds to what the mix has: as much again,
/// which is 6 decibels.
const BOOST: f32 = 1.0;
/// How long it takes to turn on or off, in seconds.
const TURN: f64 = 0.1;

/// Adds more of the center channel to a mix, where films have most of their
/// dialogue.
///
/// Mixed down, the center is as loud against the music and the noise as in a
/// cinema, which is often too quiet at home.
pub struct DialogueBoost {
    channels: usize,
    boost: Ramp,
    turn: usize,
    /// Not told yet whether it's on.
    starts: bool,
}

impl DialogueBoost {
    /// Creates a boost, which is off, for a mix with this sample rate in Hz and
    /// this number of channels.
    ///
    /// # Panics
    ///
    /// Panics if there are no channels.
    pub fn new(rate: u32, channels: usize) -> Self {
        assert!(channels > 0, "a mix has channels");
        Self {
            channels,
            boost: Ramp::new(0.0),
            turn: (f64::from(rate) * TURN) as usize,
            starts: true,
        }
    }

    /// Turns the boost on or off.
    ///
    /// The first call applies at once, so call it before the first sound. After
    /// that, the boost comes or goes in a tenth of a second.
    pub fn turn(&mut self, on: bool) {
        let starts = std::mem::take(&mut self.starts);
        let steps = if starts { 0 } else { self.turn };
        self.boost.go_to(if on { BOOST } else { 0.0 }, steps);
    }

    /// Returns `true` if the boost adds nothing.
    pub fn is_off(&self) -> bool {
        self.boost.is_settled() && self.boost.target() == 0.0
    }

    /// Adds more of the center to `mix`, the next interleaved frames of the mix.
    ///
    /// `center` is what the center channel alone gives in that mix, frame for
    /// frame. The result can be past full scale, so it needs the limiter of a
    /// [`Chain`](crate::Chain).
    pub fn add(&mut self, mix: &mut [f32], center: &[f32]) {
        let mix = mix.chunks_exact_mut(self.channels);
        for (into, center) in mix.zip(center.chunks_exact(self.channels)) {
            let boost = self.boost.next();
            for (into, center) in into.iter_mut().zip(center) {
                *into += center * boost;
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/dialogue.rs"]
mod tests;
