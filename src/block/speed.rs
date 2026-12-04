//! How fast a block plays: faster, slower, or at its own speed again, the
//! sound keeping its pitch.

use gpui::Context;

use super::block::Block;
use super::osd::{Reel, ReelRow, Roll};
use crate::app::refresh_menus;
use crate::media::tempo::{MAX_SPEED, MIN_SPEED};

/// The speeds Faster and Slower go through, and the Speed menu lists.
pub const SPEEDS: [f64; 10] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 3.0, 4.0];

/// How near two speeds are to be the same.
const NEAR: f64 = 1e-6;

impl Block {
    /// How fast it plays: 1 at its own speed.
    pub fn speed(&self) -> f64 {
        self.playback.local().speed()
    }

    /// Play at the next speed up (`faster`) or down from this one, rolling
    /// the reel of speeds to it, which stops at the fastest and slowest.
    pub fn change_speed(&mut self, faster: bool, cx: &mut Context<Self>) {
        let speed = next_speed(self.speed(), faster);
        let roll = if (speed - self.speed()).abs() < NEAR {
            Roll::Still
        } else {
            Roll::going(!faster)
        };
        self.set_speed_rolling(speed, roll, cx);
    }

    /// Play at `speed`, from `MIN_SPEED` to `MAX_SPEED`, and show the reel
    /// at it; not while it casts, as a device plays at its own.
    pub fn set_speed(&mut self, speed: f64, cx: &mut Context<Self>) {
        self.set_speed_rolling(speed, Roll::Still, cx);
    }

    fn set_speed_rolling(&mut self, speed: f64, roll: Roll, cx: &mut Context<Self>) {
        if let Some(device) = self.casting() {
            let note = format!("{} plays at its own speed", device.name);
            self.note(note, cx);
            return;
        }
        self.playback.set_speed(speed);
        self.roll_reel(speed_reel(self.speed(), roll), cx);
        refresh_menus(cx);
    }
}

/// The reel of `SPEEDS` at `speed`, rolling `roll`, `speed` among them
/// where it isn't one.
fn speed_reel(speed: f64, roll: Roll) -> Reel {
    let mut speeds = SPEEDS.to_vec();
    let at = match speeds.iter().position(|&each| each > speed - NEAR) {
        Some(at) if (speeds[at] - speed).abs() < NEAR => at,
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

/// The speed after `speed` in `SPEEDS`, `faster` or slower; the fastest
/// or slowest there is past them.
pub fn next_speed(speed: f64, faster: bool) -> f64 {
    if faster {
        SPEEDS
            .into_iter()
            .find(|&each| each > speed + NEAR)
            .unwrap_or(MAX_SPEED)
    } else {
        SPEEDS
            .into_iter()
            .rev()
            .find(|&each| each < speed - NEAR)
            .unwrap_or(MIN_SPEED)
    }
}

/// A speed as notes and menus say it: `1×`, `1.5×`, `0.25×`.
pub fn speed_text(speed: f64) -> String {
    let rounded = (speed * 100.0).round() / 100.0;
    format!("{rounded}×")
}

#[cfg(test)]
#[path = "tests/speed.rs"]
mod tests;
