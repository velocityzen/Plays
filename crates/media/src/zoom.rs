//! How far a block zooms into its picture, and which part of it shows.
//!
//! A zoom starts from the picture as the block shows it: fitted in the block,
//! or filling it. The zoom makes that picture larger, and the block cuts off
//! what does not fit. The frames keep their full resolution, so a zoom into a
//! video with more pixels than the screen shows more detail.

use gpui::{Bounds, Pixels, Point, point, px};

/// The smallest zoom, which shows the picture as fitted.
pub const MIN_ZOOM: f32 = 1.;

/// The largest zoom.
pub const MAX_ZOOM: f32 = 16.;

/// A zoom into a picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zoom {
    /// How many times as large as fitted the picture is.
    scale: f32,
    /// The point of the picture in the middle of the block, in fractions of
    /// the picture, across and down.
    center: (f32, f32),
}

impl Default for Zoom {
    /// No zoom.
    fn default() -> Self {
        Self {
            scale: MIN_ZOOM,
            center: (0.5, 0.5),
        }
    }
}

/// Where a block shows its picture without a zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    /// The area of the block. The block cuts off what is outside it.
    pub bounds: Bounds<Pixels>,
    /// The picture in it, fitted or filling it.
    pub fitted: Bounds<Pixels>,
}

impl Zoom {
    /// Returns how many times as large as fitted the picture is.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Returns the point of the picture in the middle of the block, in
    /// fractions of the picture, across and down.
    pub fn center(&self) -> (f32, f32) {
        self.center
    }

    /// Returns `true` if the picture is larger than fitted.
    pub fn is_zoomed(&self) -> bool {
        self.scale > MIN_ZOOM
    }

    /// Returns where the picture is in `room`. Parts of it can be outside.
    ///
    /// The picture has no gap between its edge and the edge of the block,
    /// unless it is too small to fill the block that way. It is then centered.
    pub fn picture(&self, room: &Room) -> Bounds<Pixels> {
        if !self.is_zoomed() {
            return room.fitted;
        }
        let size = room.fitted.size.map(|length| length * self.scale);
        let middle = room.bounds.center();
        let origin = point(
            middle.x - size.width * self.center.0,
            middle.y - size.height * self.center.1,
        );
        settled(Bounds { origin, size }, room)
    }

    /// Returns this zoom at `scale`, with the same point of the picture in the
    /// middle of the block. The scale stays between [`MIN_ZOOM`] and
    /// [`MAX_ZOOM`].
    #[must_use]
    pub fn at_scale(self, scale: f32) -> Self {
        let scale = scale.clamp(MIN_ZOOM, MAX_ZOOM);
        // Not a number is no zoom.
        if scale > MIN_ZOOM {
            Self { scale, ..self }
        } else {
            Self::default()
        }
    }

    /// Returns this zoom made `factor` times as large. The point of the
    /// picture at `at` stays there, unless the picture then leaves a gap.
    #[must_use]
    pub fn by(self, factor: f32, at: Point<Pixels>, room: &Room) -> Self {
        let now = self.picture(room);
        let next = self.at_scale(self.scale * factor);
        if !next.is_zoomed() {
            return next;
        }
        let grown = next.scale / self.scale;
        let size = room.fitted.size.map(|length| length * next.scale);
        let origin = at + (now.origin - at).map(|away| away * grown);
        next.showing(settled(Bounds { origin, size }, room), room)
    }

    /// Returns this zoom with the picture moved `by` in the block, as far as
    /// the picture goes.
    #[must_use]
    pub fn moved(self, by: Point<Pixels>, room: &Room) -> Self {
        if !self.is_zoomed() {
            return self;
        }
        let mut picture = self.picture(room);
        picture.origin += by;
        self.showing(settled(picture, room), room)
    }

    /// This zoom with the middle of `room` where `picture` has it.
    fn showing(self, picture: Bounds<Pixels>, room: &Room) -> Self {
        let middle = room.bounds.center() - picture.origin;
        let part = |middle: Pixels, length: Pixels| {
            if length > px(0.) {
                middle / length
            } else {
                0.5
            }
        };
        Self {
            center: (
                part(middle.x, picture.size.width),
                part(middle.y, picture.size.height),
            ),
            ..self
        }
    }
}

/// `picture` moved as little as it takes to leave no gap in `room`: centered
/// one way where it is smaller than the room, else over all of it.
fn settled(picture: Bounds<Pixels>, room: &Room) -> Bounds<Pixels> {
    let along = |start: Pixels, length: Pixels, from: Pixels, over: Pixels| {
        if length <= over {
            from + (over - length) / 2.
        } else {
            start.min(from).max(from + over - length)
        }
    };
    let (bounds, size) = (room.bounds, picture.size);
    Bounds {
        origin: point(
            along(
                picture.origin.x,
                size.width,
                bounds.origin.x,
                bounds.size.width,
            ),
            along(
                picture.origin.y,
                size.height,
                bounds.origin.y,
                bounds.size.height,
            ),
        ),
        size,
    }
}

#[cfg(test)]
#[path = "tests/zoom.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/zoom_properties.rs"]
mod properties;
