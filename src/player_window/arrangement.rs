//! How a window's blocks are arranged: in rows, as Settings' columns lay
//! them out as files open into it; or as they were put beside each other,
//! a tree of cells split side by side or one over another, each part
//! taking its share of the room: as many cells as its blocks need along
//! the split, each block's cell as big as every other's.

use gpui::{Bounds, EntityId, Pixels, Point, Size, point, px, size};
use serde_json::{Value, json};

use super::focus::Toward;

/// Side by side, or one over another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Row,
    Column,
}

/// Which side of a block another goes on, beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Above,
    Below,
}

impl Side {
    /// Each side, as the API names it.
    pub const NAMED: [(Side, &'static str); 4] = [
        (Side::Left, "left"),
        (Side::Right, "right"),
        (Side::Above, "above"),
        (Side::Below, "below"),
    ];

    /// Its name, as the API gives it.
    pub fn name(self) -> &'static str {
        Self::NAMED
            .iter()
            .find(|&&(side, _)| side == self)
            .map_or("left", |&(_, name)| name)
    }

    /// The side `name` names.
    pub fn named(name: &str) -> Option<Side> {
        Self::NAMED
            .iter()
            .find(|(_, named)| *named == name)
            .map(|&(side, _)| side)
    }

    /// The way a block beside another on this side sits with it.
    fn axis(self) -> Axis {
        match self {
            Side::Left | Side::Right => Axis::Row,
            Side::Above | Side::Below => Axis::Column,
        }
    }

    /// It goes after the other, in their order.
    fn after(self) -> bool {
        matches!(self, Side::Right | Side::Below)
    }

    /// The side of `bounds` a block dropped at `at` goes on: the edge
    /// it's nearest, within a quarter of the way across; none in the
    /// middle, where it takes the other's place.
    pub fn at(at: Point<Pixels>, bounds: Bounds<Pixels>) -> Option<Side> {
        let across = |at: Pixels, from: Pixels, length: Pixels| {
            if length > Pixels::ZERO {
                ((at - from) / length).clamp(0., 1.)
            } else {
                0.5
            }
        };
        let x = across(at.x, bounds.left(), bounds.size.width);
        let y = across(at.y, bounds.top(), bounds.size.height);
        let edges = [
            (x, Side::Left),
            (1. - x, Side::Right),
            (y, Side::Above),
            (1. - y, Side::Below),
        ];
        edges
            .into_iter()
            .filter(|&(near, _)| near < EDGE)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, side)| side)
    }
}

/// How far into a block, of its width or height, a block dropped there
/// goes beside it rather than in its place.
const EDGE: f32 = 0.25;

/// A cell of the window: a block, room left in a short last row of the
/// grid, or cells split side by side or one over another.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Block(EntityId),
    Gap,
    Split(Axis, Vec<Part>),
}

/// One of the cells a split holds, and its share of the room.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub share: f32,
    pub node: Node,
}

impl Part {
    fn new(share: f32, node: Node) -> Self {
        Self { share, node }
    }
}

impl Node {
    /// `blocks` in rows of `columns`, the last row's room left as it is.
    pub fn grid(blocks: &[EntityId], columns: usize) -> Option<Node> {
        let columns = columns.max(1);
        let mut rows: Vec<Part> = blocks
            .chunks(columns)
            .map(|row| {
                let mut cells: Vec<Part> = row
                    .iter()
                    .map(|&id| Part::new(1., Node::Block(id)))
                    .collect();
                cells.extend((row.len()..columns).map(|_| Part::new(1., Node::Gap)));
                Part::new(1., split(Axis::Row, cells))
            })
            .collect();
        match rows.len() {
            0 => None,
            1 => rows.pop().map(|row| row.node),
            _ => Some(Node::Split(Axis::Column, rows)),
        }
    }

    /// Its blocks, in order: across, then down, part by part.
    pub fn blocks(&self) -> Vec<EntityId> {
        let mut blocks = Vec::new();
        self.each_block(&mut |id| blocks.push(id));
        blocks
    }

    fn each_block(&self, f: &mut impl FnMut(EntityId)) {
        match self {
            Node::Block(id) => f(*id),
            Node::Gap => {}
            Node::Split(_, parts) => parts.iter().for_each(|part| part.node.each_block(f)),
        }
    }

    /// The same, with no room left: what a grid is once arranged by hand,
    /// its rows and the cells in them as they were, each its share.
    pub fn without_gaps(self) -> Option<Node> {
        self.kept(&|node| !matches!(node, Node::Gap))
    }

    /// The same without the block `id`, the others taking its room; none
    /// once none is left.
    pub fn without(self, id: EntityId) -> Option<Node> {
        self.kept(&|node| *node != Node::Block(id))
            .map(Node::balanced)
    }

    /// The same with only the blocks `keep` keeps, each taking the room of
    /// those gone; none with none.
    pub fn only(self, keep: &impl Fn(EntityId) -> bool) -> Option<Node> {
        self.kept(&|node| !matches!(node, Node::Block(id) if !keep(*id)))
            .map(Node::balanced)
    }

    /// The same with only the blocks and room `keep` keeps, tidied.
    fn kept(self, keep: &impl Fn(&Node) -> bool) -> Option<Node> {
        match self {
            Node::Split(axis, parts) => {
                let nodes = parts
                    .into_iter()
                    .filter_map(|part| part.node.kept(keep))
                    .collect();
                tidy(axis, nodes)
            }
            node => keep(&node).then_some(node),
        }
    }

    /// The same with the block `id` on `side` of the block `beside`,
    /// splitting its cell in two, or beside it in a split the same way;
    /// as it is, if `beside` isn't in it.
    pub fn with(self, id: EntityId, beside: EntityId, side: Side) -> Node {
        self.put(id, beside, side).balanced()
    }

    fn put(self, id: EntityId, beside: EntityId, side: Side) -> Node {
        let axis = side.axis();
        match self {
            Node::Block(block) if block == beside => {
                let (first, second) = ordered(Node::Block(block), Node::Block(id), side);
                Node::Split(axis, vec![Part::new(1., first), Part::new(1., second)])
            }
            Node::Block(_) | Node::Gap => self,
            Node::Split(split_axis, parts) => {
                let mut out = Vec::with_capacity(parts.len() + 1);
                for part in parts {
                    match part.node {
                        // Beside one of a split the same way: a part of its
                        // own.
                        Node::Block(block) if block == beside && split_axis == axis => {
                            let (first, second) =
                                ordered(Node::Block(block), Node::Block(id), side);
                            out.push(Part::new(1., first));
                            out.push(Part::new(1., second));
                        }
                        node => out.push(Part::new(1., node.put(id, beside, side))),
                    }
                }
                Node::Split(split_axis, out)
            }
        }
    }

    /// The same, each part's share as many cells as its blocks need along
    /// its split, side by side or one over another, for each block's cell
    /// to be as big as every other's: so none wears down to a sliver as
    /// blocks are put beside others and taken out, the room going to them
    /// all again each time.
    fn balanced(self) -> Node {
        self.balance().0
    }

    /// It balanced, and how many cells it needs across and down.
    fn balance(self) -> (Node, f32, f32) {
        let Node::Split(axis, parts) = self else {
            return (self, 1., 1.);
        };
        let (mut along, mut across) = (0_f32, 0_f32);
        let parts = parts
            .into_iter()
            .map(|part| {
                let (node, wide, high) = part.node.balance();
                let (length, breadth) = match axis {
                    Axis::Row => (wide, high),
                    Axis::Column => (high, wide),
                };
                along += length;
                across = across.max(breadth);
                Part::new(length, node)
            })
            .collect();
        let (wide, high) = match axis {
            Axis::Row => (along, across),
            Axis::Column => (across, along),
        };
        (Node::Split(axis, parts), wide, high)
    }

    /// The same with the blocks `a` and `b` in each other's places.
    pub fn swapped(mut self, a: EntityId, b: EntityId) -> Node {
        self.each_block_mut(&mut |id| {
            if *id == a {
                *id = b;
            } else if *id == b {
                *id = a;
            }
        });
        self
    }

    /// The same shape with its blocks in `order`, place by place.
    pub fn refilled(mut self, order: &[EntityId]) -> Node {
        let mut order = order.iter();
        self.each_block_mut(&mut |id| {
            if let Some(&next) = order.next() {
                *id = next;
            }
        });
        self
    }

    fn each_block_mut(&mut self, f: &mut impl FnMut(&mut EntityId)) {
        match self {
            Node::Block(id) => f(id),
            Node::Gap => {}
            Node::Split(_, parts) => parts
                .iter_mut()
                .for_each(|part| part.node.each_block_mut(f)),
        }
    }

    /// Where each block is in a window `room` big.
    pub fn cells(&self, room: Size<Pixels>) -> Vec<(EntityId, Bounds<Pixels>)> {
        let mut cells = Vec::new();
        self.lay_out(
            Bounds::new(point(Pixels::ZERO, Pixels::ZERO), room),
            &mut cells,
        );
        cells
    }

    fn lay_out(&self, bounds: Bounds<Pixels>, cells: &mut Vec<(EntityId, Bounds<Pixels>)>) {
        match self {
            Node::Block(id) => cells.push((*id, bounds)),
            Node::Gap => {}
            Node::Split(axis, parts) => {
                let total: f32 = parts.iter().map(|part| part.share).sum();
                let mut from = 0.;
                for part in parts {
                    let share = if total > 0. { part.share / total } else { 0. };
                    let part_bounds = match axis {
                        Axis::Row => Bounds::new(
                            point(bounds.left() + bounds.size.width * from, bounds.top()),
                            size(bounds.size.width * share, bounds.size.height),
                        ),
                        Axis::Column => Bounds::new(
                            point(bounds.left(), bounds.top() + bounds.size.height * from),
                            size(bounds.size.width, bounds.size.height * share),
                        ),
                    };
                    part.node.lay_out(part_bounds, cells);
                    from += share;
                }
            }
        }
    }

    /// The blocks as they're read in a window `room` big: row by row from
    /// the top, each row from the left. Cells starting within a pixel of
    /// each other start level, as parts laid out by other splits may.
    pub fn reading_order(&self, room: Size<Pixels>) -> Vec<EntityId> {
        let coordinate = |at: Pixels| f32::from(at);
        let mut cells = self.cells(room);
        cells.sort_by(|(_, a), (_, b)| coordinate(a.top()).total_cmp(&coordinate(b.top())));
        let mut read = Vec::with_capacity(cells.len());
        for row in cells.chunk_by_mut(|(_, a), (_, b)| b.top() - a.top() < px(1.)) {
            row.sort_by(|(_, a), (_, b)| coordinate(a.left()).total_cmp(&coordinate(b.left())));
            read.extend(row.iter().map(|&(id, _)| id));
        }
        read
    }

    /// The block `toward` the block `id` in a window `room` big, as they're
    /// laid out: the one just past its edge there, level with its middle,
    /// the first where two meet there. Not before or after it in their
    /// order.
    pub fn neighbor(&self, id: EntityId, toward: Toward, room: Size<Pixels>) -> Option<EntityId> {
        let cells = self.cells(room);
        let &(_, from) = cells.iter().find(|(block, _)| *block == id)?;
        self.beyond(from, toward, room)
            .filter(|&beside| beside != id)
    }

    /// The block just past the edge of `from` that's `toward` there, level
    /// with its middle, in a window `room` big; the first where two meet
    /// there.
    pub fn beyond(
        &self,
        from: Bounds<Pixels>,
        toward: Toward,
        room: Size<Pixels>,
    ) -> Option<EntityId> {
        let center = from.center();
        // A hair past its edge, where the one beside it is.
        let past = px(1.);
        let probe = match toward {
            Toward::Left => point(from.left() - past, center.y),
            Toward::Right => point(from.right() + past, center.y),
            Toward::Up => point(center.x, from.top() - past),
            Toward::Down => point(center.x, from.bottom() + past),
            Toward::Previous | Toward::Next => return None,
        };
        (self.cells(room).iter())
            .find(|(_, bounds)| bounds.contains(&probe))
            .map(|&(block, _)| block)
    }

    /// The side a block put beside the one `id` goes on, the cell being
    /// split along its longer side in a window `room` big: to its right,
    /// or below it.
    pub fn longer_side(&self, id: EntityId, room: Size<Pixels>) -> Side {
        let cells = self.cells(room);
        match cells.iter().find(|(block, _)| *block == id) {
            Some((_, bounds)) if bounds.size.height > bounds.size.width => Side::Below,
            _ => Side::Right,
        }
    }

    /// As events and `window.inspect` tell it: each block by its `name`, in
    /// rows and columns, room left as nothing.
    pub fn told(&self, name: &impl Fn(EntityId) -> Option<String>) -> Value {
        match self {
            Node::Block(id) => json!(name(*id)),
            Node::Gap => Value::Null,
            Node::Split(axis, parts) => {
                let key = match axis {
                    Axis::Row => "row",
                    Axis::Column => "column",
                };
                let told: Vec<Value> = parts.iter().map(|part| part.node.told(name)).collect();
                json!({ key: told })
            }
        }
    }
}

/// `beside` and the block `new` in order, `new` on `side` of it.
fn ordered(beside: Node, new: Node, side: Side) -> (Node, Node) {
    if side.after() {
        (beside, new)
    } else {
        (new, beside)
    }
}

/// `parts` split along `axis`, or the one part alone.
fn split(axis: Axis, mut parts: Vec<Part>) -> Node {
    if parts.len() == 1 {
        parts.remove(0).node
    } else {
        Node::Split(axis, parts)
    }
}

/// `nodes` split along `axis`, tidied: none for none, the one alone, and
/// the parts of one split the same way taken in. Their shares are for
/// `balanced` to give.
fn tidy(axis: Axis, nodes: Vec<Node>) -> Option<Node> {
    let mut tidied = Vec::with_capacity(nodes.len());
    for node in nodes {
        match node {
            Node::Split(inner, parts) if inner == axis => {
                tidied.extend(parts.into_iter().map(|part| Part::new(1., part.node)));
            }
            node => tidied.push(Part::new(1., node)),
        }
    }
    (!tidied.is_empty()).then(|| split(axis, tidied))
}

#[cfg(test)]
#[path = "tests/arrangement_properties.rs"]
mod properties;
#[cfg(test)]
#[path = "tests/arrangement.rs"]
mod tests;
