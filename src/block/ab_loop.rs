//! The A-B loop: the part of a file between two points that repeats.
//!
//! [`AbLoop`] has the two points, and says when playback goes back to A. The
//! playback of a block asks it at each tick, so a part repeats in the same way
//! here and on a cast device.
//!
//! The points and the loop are separate. A point only marks a place, and the
//! loop is turned on and off without a change to the points. A live stream can
//! have the points, to save the part as a clip, but it does not repeat.

use gpui::{App, Context};

use super::Block;
use crate::hotkeys;
use crate::time::Seconds;

/// The shortest part that can repeat, in seconds.
pub const MIN_PART: f64 = 0.1;

/// The A-B loop of a file. All times are in seconds.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AbLoop {
    /// No point is set.
    #[default]
    Unset,
    /// Only this point is set, at this time. Nothing can repeat until the
    /// other one is set too.
    One(LoopPoint, f64),
    /// Both points are set, but the loop is off.
    Off { a: f64, b: f64 },
    /// The part from `a` to `b` repeats.
    Repeats { a: f64, b: f64 },
    /// The loop is on, but the user moved playback past B, so it continues
    /// there. The part repeats again when playback is before B.
    Passed { a: f64, b: f64 },
}

/// A point of the A-B loop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopPoint {
    /// Where the part starts.
    A,
    /// Where the part ends.
    B,
}

impl LoopPoint {
    /// Returns the other point.
    #[must_use]
    pub fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }

    /// Returns the command that sets the point.
    fn command(self) -> &'static str {
        match self {
            Self::A => "block.playback.ab_loop.set_a",
            Self::B => "block.playback.ab_loop.set_b",
        }
    }
}

impl AbLoop {
    /// Returns A and B, each `None` if it is not set.
    pub fn points(self) -> (Option<f64>, Option<f64>) {
        match self {
            Self::Unset => (None, None),
            Self::One(LoopPoint::A, a) => (Some(a), None),
            Self::One(LoopPoint::B, b) => (None, Some(b)),
            Self::Off { a, b } | Self::Repeats { a, b } | Self::Passed { a, b } => {
                (Some(a), Some(b))
            }
        }
    }

    /// Returns the time of `point`, or `None` if it is not set.
    pub fn point(self, point: LoopPoint) -> Option<f64> {
        let (a, b) = self.points();
        match point {
            LoopPoint::A => a,
            LoopPoint::B => b,
        }
    }

    /// Returns `true` if both points are set, so that the loop can be turned
    /// on.
    pub fn is_set(self) -> bool {
        matches!(self.points(), (Some(_), Some(_)))
    }

    /// Returns `true` if the loop is on, also while playback is past B.
    pub fn is_on(self) -> bool {
        matches!(self, Self::Repeats { .. } | Self::Passed { .. })
    }

    /// Returns `true` if playback goes back to A when it reaches B.
    pub fn repeats(self) -> bool {
        matches!(self, Self::Repeats { .. })
    }

    /// Returns the loop turned on or off. The points stay.
    ///
    /// Playback that is past B goes back to A when the loop is turned on.
    /// Returns `None` if it cannot be on, because a point is not set.
    #[must_use]
    pub fn turned(self, on: bool) -> Option<Self> {
        match (self, on) {
            (Self::Off { a, b }, true) => Some(Self::Repeats { a, b }),
            (Self::Repeats { a, b } | Self::Passed { a, b }, false) => Some(Self::Off { a, b }),
            (Self::Unset | Self::One(..), true) => None,
            (as_it_is, _) => Some(as_it_is),
        }
    }

    /// Returns the loop with `point` at `at`. The loop stays on or off.
    ///
    /// If A is then after B, the two change places. Returns `None` if `at` is
    /// less than [`MIN_PART`] from the other point.
    #[must_use]
    pub fn with_point(self, point: LoopPoint, at: f64) -> Option<Self> {
        let Some(other) = self.point(point.other()) else {
            return Some(Self::One(point, at));
        };
        let (a, b) = (at.min(other), at.max(other));
        (b - a >= MIN_PART).then_some(match self.is_on() {
            true => Self::Repeats { a, b },
            false => Self::Off { a, b },
        })
    }

    /// Returns the loop with `point` moved to `to`, as the user drags it, and
    /// the point that the user then drags.
    ///
    /// This is the other point if `point` was dragged past it, because the two
    /// then change places. Near the other point, the dragged one stays
    /// [`MIN_PART`] away from it. A point that is not set stays so. If
    /// playback is past B, it stays past B.
    #[must_use]
    pub fn moved(self, point: LoopPoint, to: f64) -> (Self, LoopPoint) {
        if self.point(point).is_none() {
            return (self, point);
        }
        let Some(other) = self.point(point.other()) else {
            return (Self::One(point, to), point);
        };
        // How far past the other it is.
        let past = match point {
            LoopPoint::A => to - other,
            LoopPoint::B => other - to,
        };
        // Beside it, one step further apart, as either sum may be rounded.
        let (a, b, point) = match point {
            _ if past >= MIN_PART => (to.min(other), to.max(other), point.other()),
            LoopPoint::A => {
                let least = (other - MIN_PART).next_down().max(0.0);
                (to.min(least), other, point)
            }
            LoopPoint::B => (other, to.max((other + MIN_PART).next_up()), point),
        };
        let moved = match self {
            Self::Repeats { .. } => Self::Repeats { a, b },
            Self::Passed { .. } => Self::Passed { a, b },
            _ => Self::Off { a, b },
        };
        (moved, point)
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

    /// Returns the loop when playback is at `position`: a position before B
    /// makes the part repeat again.
    #[must_use]
    fn before_b_again(self, position: f64) -> Self {
        match self {
            Self::Passed { a, b } if position < b => Self::Repeats { a, b },
            other => other,
        }
    }

    /// Returns the loop after the user moved playback to `time`.
    ///
    /// B is a part of the loop, so playback goes back to A from there. Only a
    /// time after B is past it.
    #[must_use]
    pub fn sought(self, time: f64) -> Self {
        match self {
            Self::Repeats { a, b } | Self::Passed { a, b } if time <= b => Self::Repeats { a, b },
            other => other.passed(),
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

/// Why the A-B loop did not change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// A live stream does not repeat.
    Live,
    /// A and B are less than [`MIN_PART`] apart.
    TooClose,
    /// The loop cannot be on until both points are set.
    Unset,
    /// The live stream plays on another device, which counts its time from
    /// another moment.
    LiveElsewhere,
}

impl Refused {
    /// Returns the reason as a note for the user.
    pub fn note(self) -> &'static str {
        match self {
            Self::Live => "A live stream can't loop",
            Self::TooClose => "A and B are too close",
            Self::Unset => "Set A and B first",
            Self::LiveElsewhere => "A cast of a live stream has no A and B",
        }
    }
}

impl Block {
    /// Returns the A-B loop of the file.
    pub fn ab_loop(&self) -> AbLoop {
        self.playback.ab_loop()
    }

    /// Returns the number of times that playback went back from B to A.
    ///
    /// The number grows from file to file, so compare it with an earlier one.
    pub fn loop_repeats(&self) -> u64 {
        self.playback.repeats()
    }

    /// Turns the A-B loop on or off, and shows a note. The points stay.
    ///
    /// `turn` gets the current state and returns the new one.
    ///
    /// # Errors
    ///
    /// Returns an error if the loop cannot be on: for a live stream, or if a
    /// point is not set. A note says why, or how to set the points.
    pub fn turn_ab_loop(
        &mut self,
        turn: impl FnOnce(bool) -> bool,
        cx: &mut Context<Self>,
    ) -> Result<(), Refused> {
        let on = turn(self.ab_loop().is_on());
        let turned = match self.ab_loop().turned(on) {
            _ if on && self.playback.local().is_live() => Err(Refused::Live),
            Some(turned) => Ok(turned),
            None => Err(Refused::Unset),
        };
        let note = match turned {
            Ok(_) if on => "A-B Loop On".to_owned(),
            Ok(_) => "A-B Loop Off".to_owned(),
            Err(Refused::Unset) => self.how_to_set(cx),
            Err(why) => why.note().to_owned(),
        };
        match turned {
            Ok(turned) => {
                self.playback.set_ab_loop(turned);
                self.note_change(note, cx);
                Ok(())
            }
            Err(why) => {
                self.note(note, cx);
                Err(why)
            }
        }
    }

    /// Sets `point` of the A-B loop at `time`, or at the playback position,
    /// and shows a note. The loop stays on or off.
    ///
    /// If A is then after B, the two change places.
    ///
    /// # Errors
    ///
    /// Returns an error if the points are too close to each other, and for a
    /// live stream that is cast. A note says why, and the points stay as they
    /// are.
    pub fn set_loop_point(
        &mut self,
        point: LoopPoint,
        time: Option<Seconds>,
        cx: &mut Context<Self>,
    ) -> Result<(), Refused> {
        let set = self.ab_loop().with_point(point, self.point_at(time));
        let set = match set {
            _ if self.playback.local().is_live() && self.casting().is_some() => {
                Err(Refused::LiveElsewhere)
            }
            set => set.ok_or(Refused::TooClose),
        };
        match set {
            Ok(set) => {
                self.playback.set_ab_loop(set);
                self.note_points(cx);
                Ok(())
            }
            Err(why) => {
                self.note(why.note(), cx);
                Err(why)
            }
        }
    }

    /// Moves `point` of the A-B loop to `time` while the user drags it, and
    /// returns the point that the user then drags.
    ///
    /// This is the other point after a drag past it, because the two then
    /// change places. No note shows until
    /// [`let_go_of_point`](Self::let_go_of_point).
    pub fn drag_point(
        &mut self,
        point: LoopPoint,
        time: Seconds,
        cx: &mut Context<Self>,
    ) -> LoopPoint {
        let to = self.point_at(Some(time)).max(0.0);
        let (moved, point) = self.ab_loop().moved(point, to);
        self.playback.set_ab_loop(moved);
        cx.notify();
        point
    }

    /// Shows a note with the points of the A-B loop after the user dragged
    /// one.
    pub fn let_go_of_point(&mut self, cx: &mut Context<Self>) {
        self.note_points(cx);
    }

    /// Clears both points of the A-B loop, which also turns it off, and shows
    /// a note. Playback continues from its position.
    pub fn clear_ab_loop(&mut self, cx: &mut Context<Self>) {
        self.playback.set_ab_loop(AbLoop::Unset);
        self.note_points(cx);
    }

    /// Where a point asked for at `time`, or here, goes: within the file.
    fn point_at(&self, time: Option<Seconds>) -> f64 {
        let time = time.map_or_else(|| self.position(), |time| time.0);
        time.min(self.duration().unwrap_or(f64::INFINITY))
    }

    /// Say where the points are.
    fn note_points(&mut self, cx: &mut Context<Self>) {
        let live = self.playback.local().is_live();
        let note = match self.ab_loop().points() {
            // Its time is since it was opened, which says nothing to anyone.
            (Some(a), Some(b)) if live => format!("A and B set, {} apart", length(b - a)),
            (Some(_), None) if live => "A set".to_owned(),
            (None, Some(_)) if live => "B set".to_owned(),
            (Some(a), Some(b)) => format!("A at {}, B at {}", Seconds(a), Seconds(b)),
            (Some(a), None) => format!("A at {}", Seconds(a)),
            (None, Some(b)) => format!("B at {}", Seconds(b)),
            (None, None) => "A and B cleared".to_owned(),
        };
        self.note_change(note, cx);
    }

    /// How to set the points that aren't, by the keys Settings have for them.
    pub(super) fn how_to_set(&self, cx: &App) -> String {
        let missing = [(LoopPoint::A, "A"), (LoopPoint::B, "B")]
            .into_iter()
            .filter(|&(point, _)| self.ab_loop().point(point).is_none());
        let (names, by_key): (Vec<_>, Vec<_>) = missing
            .map(|(point, name)| {
                let keys = hotkeys::keys(point.command(), cx);
                let key = keys.first().map(|key| hotkeys::display(key));
                (name, key.map(|key| format!("{name} with {key}")))
            })
            .unzip();
        match by_key.into_iter().collect::<Option<Vec<_>>>() {
            Some(by_key) => format!("Set {}", by_key.join(" and ")),
            None => format!("Set {} first", names.join(" and ")),
        }
    }
}

/// `seconds`, as a person says it: "1 second", "4.2 seconds".
pub(super) fn length(seconds: f64) -> String {
    let rounded = if seconds < 10.0 {
        ((seconds * 10.0).round() / 10.0).max(0.1)
    } else {
        seconds.round()
    };
    let unit = if rounded == 1.0 { "second" } else { "seconds" };
    format!("{rounded} {unit}")
}

#[cfg(test)]
#[path = "tests/ab_loop.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/ab_loop_properties.rs"]
mod properties;
