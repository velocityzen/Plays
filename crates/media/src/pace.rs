//! How fast the last sound of a player played.
//!
//! What the mixer gives to an output is heard a moment later, on an AirPlay
//! speaker two seconds later. If the speed changes meanwhile, as it does all
//! the time while silence is skipped, the clock of the player has to know how
//! fast the sound in between plays.

use std::collections::VecDeque;

/// The most runs that are kept: far more than an output holds.
const RUNS: usize = 128;

/// The speeds at which the last sound was given to an output. It allocates
/// memory only when it is created.
pub(crate) struct Pace {
    /// The latest is the last.
    runs: VecDeque<Run>,
}

/// Sound at one speed.
struct Run {
    /// How long it is heard, in seconds.
    seconds: f64,
    /// In media seconds per second.
    speed: f64,
}

impl Pace {
    pub(crate) fn new() -> Self {
        Self {
            runs: VecDeque::with_capacity(RUNS),
        }
    }

    /// Nothing of the sound so far is to be heard any more.
    pub(crate) fn clear(&mut self) {
        self.runs.clear();
    }

    /// The next `seconds` of sound go to the output, at `speed`.
    pub(crate) fn played(&mut self, seconds: f64, speed: f64) {
        match self.runs.back_mut() {
            Some(last) if last.speed == speed => last.seconds += seconds,
            _ if seconds <= 0.0 => {}
            _ => {
                if self.runs.len() == RUNS {
                    self.runs.pop_front();
                }
                self.runs.push_back(Run { seconds, speed });
            }
        }
    }

    /// How much of the media the last `seconds` of sound are, and the speed of
    /// the first of it. Sound from before what's known was at `speed`.
    pub(crate) fn last(&self, seconds: f64, speed: f64) -> (f64, f64) {
        let mut left = seconds;
        let mut media = 0.0;
        for run in self.runs.iter().rev() {
            if left <= run.seconds {
                return (media + left * run.speed, run.speed);
            }
            media += run.seconds * run.speed;
            left -= run.seconds;
        }
        (media + left * speed, speed)
    }
}

#[cfg(test)]
#[path = "tests/pace.rs"]
mod tests;
