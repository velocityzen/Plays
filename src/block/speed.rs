//! The playback speed of a block. The sound keeps its pitch at every speed.

use gpui::Context;

use super::Block;
use super::osd::{Reel, ReelRow, Roll};
use media::tempo::{SAME_SPEED, SPEEDS, next_speed, speed_text};

impl Block {
    /// Returns the playback speed, where 1 is the normal speed.
    pub fn speed(&self) -> f64 {
        self.playback.local().speed()
    }

    /// Changes to the next higher speed (`faster`) or to the next lower one,
    /// and rolls the reel.
    ///
    /// The reel stops at the highest and the lowest speed.
    pub fn change_speed(&mut self, faster: bool, cx: &mut Context<Self>) {
        let speed = next_speed(self.speed(), faster);
        let roll = if (speed - self.speed()).abs() < SAME_SPEED {
            Roll::Still
        } else {
            Roll::going(!faster)
        };
        self.set_speed_rolling(speed, roll, cx);
    }

    /// Sets the playback speed, from `MIN_SPEED` to `MAX_SPEED`, and shows the
    /// reel at that value.
    ///
    /// During a cast to a device that plays only at its own speed, a note says
    /// so and nothing changes. Only another Plays can change its speed during
    /// a cast.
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
