//! The shape of a grid locked to its media: each block's cell as wide to
//! its height as its picture is, so none shows bars, and the cells of a row
//! as tall as each other, those of a column as wide. However blocks are
//! arranged, that leaves the grid one width at each height.

use gpui::{EntityId, HeldShape, Pixels, Size, px, size};

use super::arrangement::{Axis, Node, Part};
use ui::theme::layout::BLOCK_GAP;

/// How wide a part of the grid is at each height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// Its cells' width to their height, all together.
    ratio: f32,
    /// How much wider it is for the gaps between them; less than none with
    /// more of them down than across.
    gaps: f32,
}

impl Shape {
    /// The shape of `node`, each of its blocks' cells `ratio` wide to its
    /// height; none for room left.
    pub fn of(node: &Node, ratio: &impl Fn(EntityId) -> f32) -> Option<Self> {
        match node {
            Node::Block(id) => Some(Self::cell(ratio(*id))),
            Node::Gap => None,
            Node::Split(axis, parts) => {
                let shapes = shapes(parts, ratio);
                let gaps = f32::from(BLOCK_GAP) * shapes.len().saturating_sub(1) as f32;
                let gaps_across: f32 = match axis {
                    Axis::Row => shapes.iter().map(|shape| shape.gaps).sum(),
                    Axis::Column => shapes.iter().map(|shape| shape.gaps / shape.ratio).sum(),
                };
                Some(match axis {
                    Axis::Row => Self {
                        ratio: shapes.iter().map(|shape| shape.ratio).sum(),
                        gaps: gaps_across + gaps,
                    },
                    Axis::Column => {
                        let ratio = shapes.iter().map(|shape| shape.ratio.recip()).sum::<f32>();
                        let ratio = ratio.recip();
                        Self {
                            ratio,
                            gaps: (gaps_across - gaps) * ratio,
                        }
                    }
                })
            }
        }
    }

    fn cell(ratio: f32) -> Self {
        Self { ratio, gaps: 0. }
    }

    fn width(self, height: f32) -> f32 {
        self.ratio * height + self.gaps
    }

    fn height(self, width: f32) -> f32 {
        (width - self.gaps) / self.ratio
    }

    /// Whether a grid `size` big has it, to the pixel.
    pub fn has(self, size: Size<Pixels>) -> bool {
        let (width, height) = (f32::from(size.width), f32::from(size.height));
        (self.width(height) - width).abs() <= self.ratio.max(1.)
    }

    /// How big it is `height` tall, or as near as leaves it no smaller than
    /// `least` nor bigger than `most`. None where it's always either.
    fn sized(self, height: f32, least: Size<Pixels>, most: Size<Pixels>) -> Option<Size<Pixels>> {
        let at = |size: Size<Pixels>| (f32::from(size.height), self.height(size.width.into()));
        let ((least, narrowest), (most, widest)) = (at(least), at(most));
        let (least, most) = (least.max(narrowest), most.min(widest));
        (least <= most).then(|| {
            let height = height.clamp(least, most);
            size(px(self.width(height).round()), px(height.round()))
        })
    }

    /// How big it is, taking up `area`, but no smaller than `least` nor
    /// bigger than `most`. None where it's always either.
    pub fn covering(
        self,
        area: f32,
        least: Size<Pixels>,
        most: Size<Pixels>,
    ) -> Option<Size<Pixels>> {
        // Its width times its height.
        let root = (self.gaps * self.gaps + 4. * self.ratio * area).sqrt();
        self.sized((root - self.gaps) / (2. * self.ratio), least, most)
    }

    /// How big `node`, whose shape it is, is for no block to show smaller
    /// than its `own` size, but no smaller than `least` nor bigger than
    /// `most`. None where it's always either.
    pub fn at_own_size(
        self,
        node: &Node,
        ratio: &impl Fn(EntityId) -> f32,
        own: &impl Fn(EntityId) -> Option<Size<Pixels>>,
        least: Size<Pixels>,
        most: Size<Pixels>,
    ) -> Option<Size<Pixels>> {
        self.sized(needed(node, ratio, own), least, most)
    }

    /// As a window holds it, its grid under a toolbar `toolbar` tall, and
    /// the window no smaller than `min`.
    pub fn held(self, toolbar: Pixels, min: Size<Pixels>) -> HeldShape {
        let across = self.gaps.max(0.);
        let down = (-self.gaps).max(0.) / self.ratio;
        HeldShape {
            ratio: self.ratio,
            base: size(px(across), toolbar + px(down)),
            min,
        }
    }
}

/// The shape of each of `parts`. Room left in a row is as wide as its cells
/// are on average.
fn shapes(parts: &[Part], ratio: &impl Fn(EntityId) -> f32) -> Vec<Shape> {
    let known: Vec<Option<Shape>> = (parts.iter())
        .map(|part| Shape::of(&part.node, ratio))
        .collect();
    let cells = known.iter().flatten().count();
    let all: f32 = known.iter().flatten().map(|shape| shape.ratio).sum();
    let room = Shape::cell(if cells > 0 { all / cells as f32 } else { 1. });
    (known.into_iter())
        .map(|shape| shape.unwrap_or(room))
        .collect()
}

/// How tall `node` is for each of its blocks to show at its `own` size or
/// bigger, where that's known.
fn needed(
    node: &Node,
    ratio: &impl Fn(EntityId) -> f32,
    own: &impl Fn(EntityId) -> Option<Size<Pixels>>,
) -> f32 {
    let (axis, parts) = match node {
        Node::Block(id) => return own(*id).map_or(0., |own| own.height.into()),
        Node::Gap => return 0.,
        Node::Split(axis, parts) => (axis, parts),
    };
    let heights = parts.iter().map(|part| needed(&part.node, ratio, own));
    match axis {
        Axis::Row => heights.fold(0., f32::max),
        Axis::Column => {
            let width = (shapes(parts, ratio).into_iter().zip(heights))
                .map(|(shape, height)| shape.width(height))
                .fold(0., f32::max);
            Shape::of(node, ratio).map_or(0., |shape| shape.height(width))
        }
    }
}

/// `node`, each part's share as long as it is in its shape, each of its
/// blocks' cells `ratio` wide to its height, as tall as `room`.
pub fn fitted(node: Node, ratio: &impl Fn(EntityId) -> f32, room: Size<Pixels>) -> Node {
    let Some(shape) = Shape::of(&node, ratio) else {
        return node;
    };
    let height = f32::from(room.height);
    shared(node, ratio, shape.width(height), height)
}

fn shared(node: Node, ratio: &impl Fn(EntityId) -> f32, width: f32, height: f32) -> Node {
    let Node::Split(axis, parts) = node else {
        return node;
    };
    let shapes = shapes(&parts, ratio);
    let parts = (parts.into_iter().zip(shapes))
        .map(|(part, shape)| {
            // Some of it, however little room there is.
            let (width, height) = match axis {
                Axis::Row => (shape.width(height).max(1.), height),
                Axis::Column => (width, shape.height(width).max(1.)),
            };
            let share = match axis {
                Axis::Row => width,
                Axis::Column => height,
            };
            Part {
                share,
                node: shared(part.node, ratio, width, height),
            }
        })
        .collect();
    Node::Split(axis, parts)
}

#[cfg(test)]
#[path = "tests/lock.rs"]
mod tests;
