//! Where a block floats over the others in its window, and how big: in
//! percent of the window, so it keeps its share as the window changes size,
//! and one in a corner stays in the corner. As tall as its picture is at
//! its width, or as tall as it's told to be.

use std::ops::RangeInclusive;

use gpui::{Bounds, EntityId, Pixels, Point, ResizeEdge, Size, point, px, size};
use serde_json::{Value, json};

use super::arrangement::Node;
use super::focus::Toward;
use ui::theme::float::{MIN_SIZE, SHARE};

/// A block floating over the others.
#[derive(Clone, Debug, PartialEq)]
pub struct Float {
    pub id: EntityId,
    pub frame: Frame,
    pub home: Home,
}

/// Where a floating block was among the others, to go back to.
#[derive(Clone, Debug, PartialEq)]
pub struct Home {
    /// Its place in their order.
    pub place: usize,
    /// How they were arranged by hand with it, if they were.
    pub arranged: Option<Node>,
}

/// Where a floating block is, and how big.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// How far across the room beside it, and down the room over and under
    /// it, it is, in percent: 0 at the left or the top, 50 in the middle,
    /// 100 at the right or the bottom.
    pub x: f64,
    pub y: f64,
    /// In percent of the window's width.
    pub width: f64,
    /// In percent of the window's height; none for as tall as its picture
    /// is at its width.
    pub height: Option<f64>,
}

/// The shapes, width to height, a block takes on after its picture: a
/// taller or wider one shows with bars, for the block to have room for its
/// buttons.
const SHAPES: RangeInclusive<f32> = 0.5..=5.;

/// Where one can go from the keyboard, across and down.
const PLACES: [f64; 3] = [0., 50., 100.];

/// How near one of `PLACES` is there already.
const NEAR: f64 = 1.;

/// The corners one starts in, in the order they're taken: the traffic
/// lights are over the last.
const CORNERS: [(f64, f64); 4] = [(100., 100.), (0., 100.), (100., 0.), (0., 0.)];

/// How far across and down from a corner one is still in it.
const IN_CORNER: f64 = 25.;

impl Frame {
    /// Where a block of this `shape` starts to float in a window `room`
    /// big: in the first corner none of `others` floats in, the last taken
    /// being the first again, as wide or as tall as `SHARE` says.
    pub fn new(shape: f32, room: Size<Pixels>, others: &[Frame]) -> Self {
        let taken = |&(x, y): &(f64, f64)| {
            (others.iter())
                .any(|other| (other.x - x).abs() < IN_CORNER && (other.y - y).abs() < IN_CORNER)
        };
        let free = CORNERS.into_iter().find(|corner| !taken(corner));
        let (x, y) = free.unwrap_or(CORNERS[0]);
        let tallest = room.height * (SHARE.height as f32 / 100.);
        let widest = percent(tallest * shaped(shape), room.width);
        Self {
            x,
            y,
            width: SHARE.width.min(widest),
            height: None,
        }
    }

    /// Where it is in a window `room` big, for a picture of this `shape`,
    /// width to height.
    pub fn bounds(self, shape: f32, room: Size<Pixels>) -> Bounds<Pixels> {
        let size = self.size(shape, room);
        let at = |percent: f64, free: Pixels| free * (percent / 100.) as f32;
        let origin = point(
            at(self.x, room.width - size.width),
            at(self.y, room.height - size.height),
        );
        Bounds::new(origin, size)
    }

    fn size(self, shape: f32, room: Size<Pixels>) -> Size<Pixels> {
        let share = |percent: f64, whole: Pixels| whole * (percent / 100.) as f32;
        let width = share(self.width, room.width);
        match self.height {
            Some(height) => size(
                within(width, MIN_SIZE.width, room.width),
                within(share(height, room.height), MIN_SIZE.height, room.height),
            ),
            None => shaped_size(width, shape, room),
        }
    }

    /// The same with its top left at `to`, as far as the window has room.
    pub fn moved_to(self, to: Point<Pixels>, shape: f32, room: Size<Pixels>) -> Self {
        let size = self.size(shape, room);
        Self {
            x: place(to.x, room.width - size.width, self.x),
            y: place(to.y, room.height - size.height, self.y),
            ..self
        }
    }

    /// The same with its `edge` pulled by `by`, the one across from it
    /// staying where it is, as far as the window has room. As tall as its
    /// picture, it stays so, pulled by any: by a side, over and under where
    /// it was as far as its place says.
    pub fn resized(
        self,
        edge: ResizeEdge,
        by: Point<Pixels>,
        shape: f32,
        room: Size<Pixels>,
    ) -> Self {
        let from = self.bounds(shape, room);
        let (across, down) = pull(edge);
        // What it can grow to from the side that stays.
        let reach = |pull: f32, start: Pixels, end: Pixels, whole: Pixels| match pull {
            pull if pull > 0. => whole - start,
            pull if pull < 0. => end,
            _ => whole,
        };
        let most = size(
            reach(across, from.left(), from.right(), room.width),
            reach(down, from.top(), from.bottom(), room.height),
        );
        let pulled = size(
            from.size.width + by.x * across,
            from.size.height + by.y * down,
        );
        let size = if self.height.is_some() {
            size(
                within(pulled.width, MIN_SIZE.width, most.width),
                within(pulled.height, MIN_SIZE.height, most.height),
            )
        } else {
            let width = if across == 0. {
                pulled.height * shaped(shape)
            } else if down == 0. {
                pulled.width
            } else {
                along(from.size, pulled)
            };
            shaped_size(width, shape, most)
        };
        let origin = point(
            if across < 0. {
                from.right() - size.width
            } else {
                from.left()
            },
            if down < 0. {
                from.bottom() - size.height
            } else {
                from.top()
            },
        );
        let placed = |pull: f32, at: Pixels, free: Pixels, was: f64| {
            if pull == 0. {
                was
            } else {
                place(at, free, was)
            }
        };
        Self {
            x: placed(across, origin.x, room.width - size.width, self.x),
            y: placed(down, origin.y, room.height - size.height, self.y),
            width: percent(size.width, room.width),
            height: self.height.map(|_| percent(size.height, room.height)),
        }
    }

    /// The same at the next of the left, the middle and the right, or the
    /// top, the middle and the bottom, `toward` there; none at the last.
    pub fn stepped(self, toward: Toward) -> Option<Self> {
        let on = |at: f64| PLACES.into_iter().find(|&place| place > at + NEAR);
        let back = |at: f64| PLACES.into_iter().rev().find(|&place| place < at - NEAR);
        match toward {
            Toward::Left => back(self.x).map(|x| Self { x, ..self }),
            Toward::Right => on(self.x).map(|x| Self { x, ..self }),
            Toward::Up => back(self.y).map(|y| Self { y, ..self }),
            Toward::Down => on(self.y).map(|y| Self { y, ..self }),
            Toward::Previous | Toward::Next => None,
        }
    }

    /// As events and `block.inspect` tell it, to a hundredth of a percent.
    pub fn told(self) -> Value {
        let told = |percent: f64| (percent * 100.).round() / 100.;
        json!({
            "x": told(self.x),
            "y": told(self.y),
            "width": told(self.width),
            "height": self.height.map(told),
        })
    }
}

/// `shape` as a block takes it on: 16:9 for one that's none.
fn shaped(shape: f32) -> f32 {
    if shape.is_finite() && shape > 0. {
        shape.clamp(*SHAPES.start(), *SHAPES.end())
    } else {
        16. / 9.
    }
}

/// `length`, no shorter than `least`, but no longer than `most`.
fn within(length: Pixels, least: Pixels, most: Pixels) -> Pixels {
    length.max(least).min(most)
}

/// A block of this `shape`, `width` wide, no smaller than
/// `MIN_SIZE`, but no bigger than `most`.
fn shaped_size(width: Pixels, shape: f32, most: Size<Pixels>) -> Size<Pixels> {
    let shape = shaped(shape);
    let least = MIN_SIZE.width.max(MIN_SIZE.height * shape);
    let width = within(width, least, most.width.min(most.height * shape));
    size(width, width / shape)
}

/// How wide a block `from` big is, its corner pulled for it to be `pulled`
/// big, that keeps its shape: as far along its diagonal.
fn along(from: Size<Pixels>, pulled: Size<Pixels>) -> Pixels {
    let (width, height) = (f32::from(from.width), f32::from(from.height));
    let diagonal = width * width + height * height;
    if diagonal <= 0. {
        return pulled.width;
    }
    let onto = f32::from(pulled.width) * width + f32::from(pulled.height) * height;
    from.width * (onto / diagonal)
}

/// How far across, and how far down, `edge` is pulled as the mouse goes
/// right and down: back, not at all or on.
fn pull(edge: ResizeEdge) -> (f32, f32) {
    match edge {
        ResizeEdge::Top => (0., -1.),
        ResizeEdge::TopRight => (1., -1.),
        ResizeEdge::Right => (1., 0.),
        ResizeEdge::BottomRight => (1., 1.),
        ResizeEdge::Bottom => (0., 1.),
        ResizeEdge::BottomLeft => (-1., 1.),
        ResizeEdge::Left => (-1., 0.),
        ResizeEdge::TopLeft => (-1., -1.),
    }
}

/// `length` in percent of `whole`.
fn percent(length: Pixels, whole: Pixels) -> f64 {
    if whole > Pixels::ZERO {
        f64::from(length / whole) * 100.
    } else {
        100.
    }
}

/// How far `at` is across `free`, the room beside a block, in percent; as
/// it `was` where it leaves none.
fn place(at: Pixels, free: Pixels, was: f64) -> f64 {
    if free < px(0.5) {
        was
    } else {
        percent(at, free).clamp(0., 100.)
    }
}

#[cfg(test)]
#[path = "tests/float_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/float.rs"]
mod tests;
