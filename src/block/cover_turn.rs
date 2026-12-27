//! The animation that turns the cover of one sound file into the cover of the
//! next.
//!
//! The cover turns about its vertical axis, as if the next cover were on its
//! back.

use std::f32::consts::{FRAC_PI_2, PI};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{Bounds, ImageId, Pixels, Projection, RenderImage, ease_in_out};

use ui::theme::player::COVER_TURN_DISTANCE;

/// What shows for a cover: its picture, or, with none, what stands in for
/// it.
pub(super) type Side = Option<Arc<RenderImage>>;

/// The cover a block shows, and the one it turns over from.
#[derive(Default)]
pub(super) struct CoverTurn {
    /// The one that shows from now on; none till it's known whether there
    /// is one.
    shown: Option<Side>,
    turning: Option<Turning>,
}

/// A cover turning over: from `from` facing, at 0, to the one shown facing,
/// at π.
struct Turning {
    from: Side,
    /// How far over it was as it set off, in radians, and when, and how
    /// long the rest of the way takes.
    start: f32,
    since: Instant,
    over: Duration,
}

impl Turning {
    /// How far over it is at `now`, in radians, slower as it sets off and as
    /// it ends; π once it's done.
    fn at(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.since);
        if elapsed >= self.over {
            return PI;
        }
        let part = elapsed.as_secs_f32() / self.over.as_secs_f32();
        self.start + (PI - self.start) * ease_in_out(part)
    }
}

impl CoverTurn {
    /// Show `cover` from `now` on, turning over into it from what faces
    /// now, all the way in `over`; at once, where nothing shows, and with
    /// no turn from the same picture, as another file of its album has.
    /// Returns the covers it's done with, to let go of.
    pub(super) fn follow(
        &mut self,
        cover: Side,
        now: Instant,
        over: Duration,
    ) -> Vec<Arc<RenderImage>> {
        let before = self.pictures();
        if !self.turning(now) {
            self.turning = None;
        }
        if let Some((facing, turned)) = self.at(now) {
            let shown = self
                .shown
                .as_ref()
                .is_some_and(|shown| is_one(shown, &cover));
            if !shown {
                // The same picture turns the rest of the way, or back.
                let (from, start) = if looks_alike(facing, &cover) {
                    (cover.clone(), PI + turned)
                } else {
                    (facing.clone(), turned)
                };
                let over = over.mul_f32((PI - start).abs() / PI);
                self.turning = (!over.is_zero()).then_some(Turning {
                    from,
                    start,
                    since: now,
                    over,
                });
            }
        }
        self.shown = Some(cover);
        let kept: Vec<ImageId> = self.pictures().iter().map(|kept| kept.id).collect();
        (before.into_iter())
            .filter(|before| !kept.contains(&before.id))
            .collect()
    }

    /// The side that faces at `now`, and how far it's turned, in radians:
    /// from -π/2, its left edge the far one, over 0, facing all the way, to
    /// π/2, its right edge the far one. None while nothing shows.
    pub(super) fn at(&self, now: Instant) -> Option<(&Side, f32)> {
        let shown = self.shown.as_ref()?;
        Some(match &self.turning {
            Some(turning) => match turning.at(now) {
                angle if angle < FRAC_PI_2 => (&turning.from, angle),
                angle => (shown, angle - PI),
            },
            None => (shown, 0.),
        })
    }

    /// Whether it's still turning at `now`.
    pub(super) fn turning(&self, now: Instant) -> bool {
        (self.turning.as_ref()).is_some_and(|turning| turning.at(now) != PI)
    }

    /// The covers it draws, the one it turns over from too.
    pub(super) fn pictures(&self) -> Vec<Arc<RenderImage>> {
        let from = self.turning.as_ref().map(|turning| &turning.from);
        let sides = from.into_iter().chain(&self.shown);
        sides.flatten().cloned().collect()
    }

    /// Show nothing, and take the covers it drew, to let go of.
    pub(super) fn take(&mut self) -> Vec<Arc<RenderImage>> {
        let pictures = self.pictures();
        *self = Self::default();
        pictures
    }
}

/// Whether both are the one picture, or none.
fn is_one(one: &Side, other: &Side) -> bool {
    one.as_ref().map(|one| one.id) == other.as_ref().map(|other| other.id)
}

/// Whether both look the same: pixel for pixel, or none.
fn looks_alike(one: &Side, other: &Side) -> bool {
    match (one, other) {
        (Some(one), Some(other)) => {
            one.id == other.id
                || (one.size(0) == other.size(0) && one.as_bytes(0) == other.as_bytes(0))
        }
        (None, None) => true,
        _ => false,
    }
}

/// How what's in `room` is drawn `turned` about the vertical axis through
/// its middle, in radians, as `CoverTurn::at` says: in perspective, its near
/// edge as near as it is facing, so that it never leaves its room.
pub(super) fn projection(room: Bounds<Pixels>, turned: f32) -> Projection {
    let center = room.center();
    let [x, y, width] = [center.x, center.y, room.size.width].map(f32::from);
    let (sin, cos) = turned.sin_cos();
    let distance = (width * COVER_TURN_DISTANCE).max(1.);
    // How many times as far off as the near edge a point is, by where it is
    // across.
    let far = [
        sin / distance,
        0.,
        1. + (width / 2. * sin.abs() - x * sin) / distance,
    ];
    // Shrunk by that about the middle.
    let about = |middle: f32, [a, b, c]: [f32; 3]| {
        [
            a + middle * far[0],
            b + middle * far[1],
            c + middle * far[2],
        ]
    };
    Projection {
        matrix: [about(x, [cos, 0., -x * cos]), about(y, [0., 1., -y]), far],
        ..Projection::IDENTITY
    }
}

#[cfg(test)]
#[path = "tests/cover_turn.rs"]
mod tests;
