//! The orientation of a picture: quarter turns and mirroring.
//!
//! A video can request an orientation in its display matrix. For example, a
//! phone records sideways and stores how to turn the picture. The viewer can
//! add more turns and flips.

use ffmpeg::codec;
use ffmpeg_next as ffmpeg;
use ffmpeg_safe::DisplayMatrix;

/// One of the eight ways to place a picture on its rectangle.
///
/// The picture is first mirrored from left to right, or not. Then it is turned
/// clockwise by zero to three quarter turns.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Orientation {
    /// Quarter turns clockwise, 0 to 3.
    turns: u8,
    /// Mirrored left to right, before turning.
    mirrored: bool,
}

impl Orientation {
    /// The orientation of the picture as decoded: no turns and no mirroring.
    pub const UPRIGHT: Self = Self {
        turns: 0,
        mirrored: false,
    };

    /// Creates an orientation that mirrors the picture if `mirrored` is
    /// `true`, then turns it clockwise by `turns` quarter turns. Negative
    /// turns go counterclockwise.
    pub fn new(turns: i32, mirrored: bool) -> Self {
        Self {
            turns: turns.rem_euclid(4) as u8,
            mirrored,
        }
    }

    /// Returns the number of clockwise quarter turns after the mirroring, from
    /// 0 to 3.
    pub fn clockwise_turns(self) -> u8 {
        self.turns
    }

    /// Returns `true` if the picture is mirrored from left to right before it
    /// is turned.
    pub fn is_mirrored(self) -> bool {
        self.mirrored
    }

    /// Returns `true` if the picture lies on its side, so that its width and
    /// height change places.
    pub fn is_sideways(self) -> bool {
        self.turns % 2 == 1
    }

    /// Returns this orientation with `quarter_turns` more clockwise turns.
    /// Negative turns go counterclockwise.
    pub fn rotated(self, quarter_turns: i32) -> Self {
        Self::new(i32::from(self.turns) + quarter_turns, self.mirrored)
    }

    /// Returns this orientation with the visible picture flipped from left to
    /// right.
    pub fn flipped_horizontally(self) -> Self {
        Self::new(-i32::from(self.turns), !self.mirrored)
    }

    /// Returns this orientation with the visible picture flipped upside down.
    pub fn flipped_vertically(self) -> Self {
        self.flipped_horizontally().rotated(2)
    }

    /// Combines two orientations: `before` is applied first, then this one.
    pub fn after(self, before: Self) -> Self {
        let turns = if self.mirrored {
            i32::from(self.turns) - i32::from(before.turns)
        } else {
            i32::from(self.turns) + i32::from(before.turns)
        };
        Self::new(turns, self.mirrored != before.mirrored)
    }

    /// Returns the matrix that moves a point of the picture to its new place,
    /// as `[[xx, xy], [yx, yy]]`.
    ///
    /// The new point is `x' = xx * x + xy * y` and `y' = yx * x + yy * y`. The
    /// origin is the center of the picture, x goes to the right, and y goes
    /// down.
    pub fn matrix(self) -> [[f32; 2]; 2] {
        let sign = if self.mirrored { -1.0 } else { 1.0 };
        // A quarter turn clockwise takes (x, y) to (-y, x); mirroring
        // first negates x.
        match self.turns {
            0 => [[sign, 0.0], [0.0, 1.0]],
            1 => [[0.0, -1.0], [sign, 0.0]],
            2 => [[-sign, 0.0], [0.0, -1.0]],
            _ => [[0.0, 1.0], [-sign, 0.0]],
        }
    }

    /// Returns the orientation that a video stream requests in the display
    /// matrix of its codec parameters.
    ///
    /// The result is [`UPRIGHT`](Self::UPRIGHT) if the stream has no display
    /// matrix. Other angles are rounded to the nearest quarter turn.
    pub fn of(parameters: &codec::Parameters) -> Self {
        ffmpeg_safe::coded::<DisplayMatrix>(parameters)
            .and_then(|matrix| matrix.turns())
            .map_or(Self::UPRIGHT, |(turns, mirrored)| {
                Self::new(turns.into(), mirrored)
            })
    }
}

#[cfg(test)]
#[path = "tests/orientation.rs"]
mod tests;
