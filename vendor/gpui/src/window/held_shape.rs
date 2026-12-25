//! Plays: a window that keeps its shape as the user resizes it (see
//! PLAYS.md).

use crate::{Pixels, Size, Window, px, size};

/// The shape a window holds as the user resizes it: past `base`, it is
/// `ratio` times as wide as it is tall.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HeldShape {
    /// Width to height, above none.
    pub ratio: f32,
    /// What stays as big whatever the window's size is, such as a toolbar's
    /// height, or the gaps between what it shows.
    pub base: Size<Pixels>,
    /// The least the window can be, both ways.
    pub min: Size<Pixels>,
}

impl HeldShape {
    /// How wide the window is, `height` tall.
    pub fn width_at(&self, height: Pixels) -> Pixels {
        (height - self.base.height) * self.ratio + self.base.width
    }

    /// How tall the window is, `width` wide.
    pub fn height_at(&self, width: Pixels) -> Pixels {
        (width - self.base.width) / self.ratio + self.base.height
    }

    /// The size nearest `to` that has the shape, as `led` leads it there:
    /// no smaller than it can be, nor, where that leaves any, bigger than
    /// `most`.
    fn held(&self, to: Size<Pixels>, led: Led, most: Option<Size<Pixels>>) -> Size<Pixels> {
        let height = match led {
            Led::Width => self.height_at(to.width),
            Led::Height => to.height,
            // The point of the shape's line nearest the pointer's.
            Led::Both => {
                let across = to.width - self.base.width;
                let down = to.height - self.base.height;
                (across * self.ratio + down) / (self.ratio * self.ratio + 1.) + self.base.height
            }
        };
        let least = self.min.height.max(self.height_at(self.min.width));
        let height = match most {
            Some(most) => height.min(most.height.min(self.height_at(most.width))),
            None => height,
        }
        .max(least);
        size(self.width_at(height).round(), height.round())
    }
}

/// What the user drags: a side of the window, or a corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Led {
    Width,
    Height,
    Both,
}

/// The shape a platform's window holds, and the resize under way.
#[derive(Debug, Default)]
pub(crate) struct ShapeHold {
    shape: Option<HeldShape>,
    resize: Option<Resize>,
}

/// A resize the user has started and not let go of.
#[derive(Clone, Copy, Debug)]
struct Resize {
    /// How big the window was.
    from: Size<Pixels>,
    /// None till one side is asked to be another length.
    led: Option<Led>,
}

impl Resize {
    /// What the user drags, the window asked to be `to` where it is `now`.
    /// A side not dragged is asked to be as long as it was at the start, or
    /// as it is now, as the system has it. Once both were dragged, it's a
    /// corner.
    fn led(&mut self, now: Size<Pixels>, to: Size<Pixels>) -> Option<Led> {
        let apart = |a: Pixels, b: Pixels| (a - b).abs() >= px(1.);
        let across = apart(to.width, self.from.width) && apart(to.width, now.width);
        let down = apart(to.height, self.from.height) && apart(to.height, now.height);
        self.led = match (self.led, across, down) {
            (led, false, false) => led,
            (None | Some(Led::Width), true, false) => Some(Led::Width),
            (None | Some(Led::Height), false, true) => Some(Led::Height),
            _ => Some(Led::Both),
        };
        self.led
    }
}

impl ShapeHold {
    /// Hold `shape` from now on, or none. Whether it held another.
    pub(crate) fn hold(&mut self, shape: Option<HeldShape>) -> bool {
        std::mem::replace(&mut self.shape, shape) != shape
    }

    /// How big a window that is `now` big goes, asked to be `to` as the user
    /// resizes it: no bigger than `most`, where that's known.
    pub(crate) fn resized(
        &mut self,
        now: Size<Pixels>,
        to: Size<Pixels>,
        most: Option<Size<Pixels>>,
    ) -> Size<Pixels> {
        let Some(shape) = self.shape else {
            return to;
        };
        let resize = self.resize.get_or_insert(Resize {
            from: now,
            led: None,
        });
        match resize.led(now, to) {
            Some(led) => shape.held(to, led, most),
            None => now,
        }
    }

    /// The user let go of the window.
    pub(crate) fn let_go(&mut self) {
        self.resize = None;
    }
}

impl Window {
    /// Hold `shape` as the user resizes the window from now on, or, with
    /// none, let it be any size. It stays the size it is till then. X11's
    /// window managers hold it, those that do.
    pub fn hold_shape(&self, shape: Option<HeldShape>) {
        self.platform_window.hold_shape(shape);
    }
}

#[cfg(test)]
#[path = "tests/held_shape.rs"]
mod tests;
