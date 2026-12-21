//! How fast a block plays: faster, slower, or at its own speed again, the
//! sound keeping its pitch.

use gpui::Context;

use super::Block;
use super::osd::{Reel, ReelRow, Roll};
use media::tempo::{SAME_SPEED, SPEEDS, next_speed, speed_text};

impl Block {
    /// How fast it plays: 1 at its own speed.
    pub fn speed(&self) -> f64 {
        self.playback.local().speed()
    }

    /// Play at the next speed up (`faster`) or down from this one, rolling
    /// the reel of speeds to it, which stops at the fastest and slowest.
    pub fn change_speed(&mut self, faster: bool, cx: &mut Context<Self>) {
        let speed = next_speed(self.speed(), faster);
        let roll = if (speed - self.speed()).abs() < SAME_SPEED {
            Roll::Still
        } else {
            Roll::going(!faster)
        };
        self.set_speed_rolling(speed, roll, cx);
    }

    /// Play at `speed`, from `MIN_SPEED` to `MAX_SPEED`, and show the reel
    /// at it; not while it casts to a device that plays at its own speed,
    /// as all but another Plays do.
    pub fn set_speed(&mut self, speed: f64, cx: &mut Context<Self>) {
        self.set_speed_rolling(speed, Roll::Still, cx);
    }

    fn set_speed_rolling(&mut self, speed: f64, roll: Roll, cx: &mut Context<Self>) {
        if let Some(device) = self.casting()
            && !device.kind.plays_itself()
        {
            let note = format!("{} plays at its own speed", device.name);
            self.note(note, cx);
            return;
        }
        self.playback.set_speed(speed);
        self.roll_reel(speed_reel(self.speed(), roll), cx);
    }
}

/// The reel of `SPEEDS` at `speed`, rolling `roll`, `speed` among them
/// where it isn't one.
fn speed_reel(speed: f64, roll: Roll) -> Reel {
    let mut speeds = SPEEDS.to_vec();
    let at = match speeds.iter().position(|&each| each > speed - SAME_SPEED) {
        Some(at) if (speeds[at] - speed).abs() < SAME_SPEED => at,
        Some(at) => {
            speeds.insert(at, speed);
            at
        }
        None => {
            speeds.push(speed);
            speeds.len() - 1
        }
    };
    let rows = speeds
        .into_iter()
        .map(|speed| ReelRow::named(speed_text(speed)))
        .collect();
    Reel::ended(rows, at, roll)
}

#[cfg(test)]
#[path = "tests/speed.rs"]
mod tests;
