//! The A-B loop: the part of a file between two points that repeats.
//!
//! [`AbLoop`] has the two points, and says when playback goes back to A. The
//! playback of a block asks it at each tick, so a part repeats in the same way
//! here and on a cast device.

use gpui::Context;

use super::Block;
use crate::time::Seconds;

/// The shortest part that can repeat, in seconds.
pub const MIN_PART: f64 = 0.1;

/// The A-B loop of a file. All times are in seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AbLoop {
    /// No point is set.
    #[default]
    Off,
    /// Only A is set. Nothing repeats until B is set too.
    Starts(f64),
    /// The part from `a` to `b` repeats.
    Repeats { a: f64, b: f64 },
    /// The user moved playback past B, so it continues there. The part repeats
    /// again when playback is before B.
    Passed { a: f64, b: f64 },
}

impl AbLoop {
    /// Returns A and B, each `None` if it is not set.
    pub fn points(self) -> (Option<f64>, Option<f64>) {
        match self {
            Self::Off => (None, None),
            Self::Starts(a) => (Some(a), None),
            Self::Repeats { a, b } | Self::Passed { a, b } => (Some(a), Some(b)),
        }
    }

    /// Returns `true` if both points are set.
    pub fn is_set(self) -> bool {
        matches!(self, Self::Repeats { .. } | Self::Passed { .. })
    }

    /// Returns `true` if playback goes back to A when it reaches B.
    pub fn repeats(self) -> bool {
        matches!(self, Self::Repeats { .. })
    }

    /// Returns the loop with A at `a`.
    ///
    /// B stays if it is at least [`MIN_PART`] after A. Otherwise it is
    /// cleared.
    #[must_use]
    pub fn with_a(self, a: f64) -> Self {
        match self.points() {
            (_, Some(b)) if b - a >= MIN_PART => Self::Repeats { a, b },
            _ => Self::Starts(a),
        }
    }

    /// Returns the loop with B at `b`. Without A, the part starts at the start
    /// of the file.
    ///
    /// Returns `None` if `b` is not at least [`MIN_PART`] after A.
    #[must_use]
    pub fn with_b(self, b: f64) -> Option<Self> {
        let a = self.points().0.unwrap_or(0.0);
        (b - a >= MIN_PART).then_some(Self::Repeats { a, b })
    }

    /// Returns the loop after the user marks the position `at`.
    ///
    /// The first mark sets A, the second sets B, and the third clears both. If
    /// the second is not after A, it moves A there.
    #[must_use]
    pub fn marked(self, at: f64) -> Self {
        match self {
            Self::Off => Self::Starts(at),
            Self::Starts(_) => self.with_b(at).unwrap_or(Self::Starts(at)),
            Self::Repeats { .. } | Self::Passed { .. } => Self::Off,
        }
    }

    /// Returns the loop with playback past B, so that it does not go back to
    /// A.
    #[must_use]
    pub fn passed(self) -> Self {
        match self {
            Self::Repeats { a, b } => Self::Passed { a, b },
            other => other,
        }
    }

    /// Returns the loop when playback is at `position`, or moves there: a
    /// position before B makes the part repeat again.
    #[must_use]
    fn before_b_again(self, position: f64) -> Self {
        match self {
            Self::Passed { a, b } if position < b => Self::Repeats { a, b },
            other => other,
        }
    }

    /// Returns the loop after the user moved playback to `time`.
    #[must_use]
    pub fn sought(self, time: f64) -> Self {
        match self {
            Self::Repeats { b, .. } if time >= b => self.passed(),
            _ => self.before_b_again(time),
        }
    }

    /// Returns the loop at the playback position `position`, and the time to
    /// go back to, if playback is to go back now.
    ///
    /// `ended` is `true` if the file played to its end. The end counts as B.
    #[must_use]
    pub fn played(self, position: f64, ended: bool) -> (Self, Option<f64>) {
        let now = self.before_b_again(position);
        match now {
            Self::Repeats { a, b } if ended || position >= b => (now, Some(a)),
            _ => (now, None),
        }
    }
}

/// Why a point of the A-B loop was not set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A live stream does not repeat.
    Live,
    /// B is not after A, or is less than [`MIN_PART`] after it.
    TooShort,
}

impl Refused {
    /// Returns the reason as a note for the user.
    pub fn note(self) -> &'static str {
        match self {
            Self::Live => "A live stream can't loop",
            Self::TooShort => "B must come after A",
        }
    }
}

impl Block {
    /// Returns the A-B loop of the file.
    pub fn ab_loop(&self) -> AbLoop {
        self.playback.ab_loop()
    }

    /// Marks the playback position for the A-B loop, and shows a note.
    ///
    /// The first mark sets A, the second sets B, and the third clears both. A
    /// live stream only shows a note.
    pub fn mark_ab_loop(&mut self, cx: &mut Context<Self>) {
        let marked = self.ab_loop().marked(self.position());
        // The note says why not.
        let _ = self.change_ab_loop(Ok(marked), cx);
    }

    /// Sets point A of the A-B loop at `time`, or at the playback position,
    /// and shows a note. B is cleared if it is not after A.
    ///
    /// # Errors
    ///
    /// Returns an error for a live stream, and a note says so.
    pub fn set_point_a(
        &mut self,
        time: Option<Seconds>,
        cx: &mut Context<Self>,
    ) -> Result<(), Refused> {
        let set = self.ab_loop().with_a(self.point_at(time));
        self.change_ab_loop(Ok(set), cx)
    }

    /// Sets point B of the A-B loop at `time`, or at the playback position,
    /// and shows a note. Without A, the part starts at the start of the file.
    ///
    /// # Errors
    ///
    /// Returns an error if B is not after A, and for a live stream. A note
    /// says why, and the points stay as they are.
    pub fn set_point_b(
        &mut self,
        time: Option<Seconds>,
        cx: &mut Context<Self>,
    ) -> Result<(), Refused> {
        let set = self.ab_loop().with_b(self.point_at(time));
        self.change_ab_loop(set.ok_or(Refused::TooShort), cx)
    }

    /// Clears both points of the A-B loop, and shows a note. Playback
    /// continues from its position.
    pub fn clear_ab_loop(&mut self, cx: &mut Context<Self>) {
        self.playback.set_ab_loop(AbLoop::Off);
        self.note_ab_loop(cx);
    }

    /// Where a point asked for at `time`, or here, goes: within the file.
    fn point_at(&self, time: Option<Seconds>) -> f64 {
        let time = time.map_or_else(|| self.position(), |time| time.0);
        time.min(self.duration().unwrap_or(f64::INFINITY))
    }

    /// Repeat the part `to` says, or say why not.
    fn change_ab_loop(
        &mut self,
        to: Result<AbLoop, Refused>,
        cx: &mut Context<Self>,
    ) -> Result<(), Refused> {
        let to = match self.playback.local().is_live() {
            true => Err(Refused::Live),
            false => to,
        };
        match to {
            Ok(to) => {
                self.playback.set_ab_loop(to);
                self.note_ab_loop(cx);
                Ok(())
            }
            Err(why) => {
                self.note(why.note(), cx);
                Err(why)
            }
        }
    }

    fn note_ab_loop(&mut self, cx: &mut Context<Self>) {
        let note = match self.ab_loop().points() {
            (Some(a), Some(b)) => format!("A-B loop: {} to {}", Seconds(a), Seconds(b)),
            (Some(a), None) => format!("A at {}", Seconds(a)),
            _ => "A-B loop off".to_owned(),
        };
        self.note_change(note, cx);
    }
}

#[cfg(test)]
#[path = "tests/ab_loop.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/ab_loop_properties.rs"]
mod properties;
