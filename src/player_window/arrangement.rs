//! The arrangement of the blocks in the grid of a window.
//!
//! The blocks are in rows, with the number of columns from Settings, until the
//! user puts one beside another. From then on, the arrangement is a tree. A
//! node is a block, or a split of its space side by side or one above another.
//! Each part of a split gets space for the cells that it needs, so all blocks
//! have cells of the same size.

use gpui::{Bounds, EntityId, Pixels, Point, Size, point, px, size};
use serde_json::{Value, json};

use super::focus::Toward;

/// The direction of a split: side by side, or one above another.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Row,
    Column,
}

/// A side of a block, where another block can go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Above,
    Below,
}

impl Side {
    /// All sides, with their names in the API.
    pub const NAMED: [(Side, &'static str); 4] = [
        (Side::Left, "left"),
        (Side::Right, "right"),
        (Side::Above, "above"),
        (Side::Below, "below"),
    ];

    /// Returns the name of the side in the API.
    pub fn name(self) -> &'static str {
        Self::NAMED
            .iter()
            .find(|&&(side, _)| side == self)
            .map_or("left", |&(_, name)| name)
    }

    /// Returns the side with this name in the API, or `None` if there is none.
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

    /// Returns the side of `bounds` where a block dropped at `at` goes.
    ///
    /// This is the nearest edge, if it is closer than a quarter of the width
    /// or the height. Returns `None` in the middle, where the dropped block
    /// takes the place of the other one.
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

/// A part of the space of a window.
///
/// This is a block, an empty cell at the end of the last row, or a split into
/// parts.
#[derive(Clone, Debug, PartialEq)]
pub enum Node {
    Block(EntityId),
    Gap,
    Split(Axis, Vec<Part>),
}

/// A part of a split, with its share of the space. The share is relative to
/// the shares of the other parts.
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
    /// Arranges `blocks` in rows with the given number of columns. Returns
    /// `None` if there are no blocks.
    ///
    /// If the last row is not full, the rest of it stays empty.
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

    /// Returns the blocks in order, part by part: from left to right in a row,
    /// and from top to bottom in a column.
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

    /// Removes the empty cells, and gives their space to the other cells of
    /// the row. Returns `None` if no block is left.
    pub fn without_gaps(self) -> Option<Node> {
        self.kept(&|node| !matches!(node, Node::Gap))
    }

    /// Removes the block `id`, and gives its space to the other blocks.
    /// Returns `None` if no block is left.
    pub fn without(self, id: EntityId) -> Option<Node> {
        self.kept(&|node| *node != Node::Block(id))
            .map(Node::balanced)
    }

    /// Keeps only the blocks for which `keep` returns `true`, and gives them
    /// the space of the others. Returns `None` if no block is left.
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

    /// Adds the block `id` on the given side of the block `beside`.
    ///
    /// This splits the cell of `beside`, or adds a part if the cell is already
    /// in a split of the same direction. If `beside` is not in the
    /// arrangement, the block is not added.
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

    /// Swaps the places of the blocks `a` and `b`.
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

    /// Fills the places of the arrangement with the blocks in `order`.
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

    /// Returns the bounds of each block in a window with the size `room`.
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

    /// Returns the blocks in reading order in a window with the size `room`:
    /// row by row from the top, and each row from the left.
    ///
    /// Cells whose top edges differ by less than a pixel count as one row,
    /// because the positions in different splits can differ slightly.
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

    /// Returns the block next to the block `id` in the direction `toward`, in
    /// a window with the size `room`.
    ///
    /// This is the block directly past the middle of the edge. If two blocks
    /// meet there, it is the first of them. The result is `None` for
    /// [`Toward::Previous`] and [`Toward::Next`], which refer to the order of
    /// the blocks.
    pub fn neighbor(&self, id: EntityId, toward: Toward, room: Size<Pixels>) -> Option<EntityId> {
        let cells = self.cells(room);
        let &(_, from) = cells.iter().find(|(block, _)| *block == id)?;
        self.beyond(from, toward, room)
            .filter(|&beside| beside != id)
    }

    /// Returns the block directly past the edge of `from` in the direction
    /// `toward`, in a window with the size `room`.
    ///
    /// It works in the same way as [`neighbor`](Self::neighbor), but for any
    /// area of the window.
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

    /// Returns the side where a new block goes beside the block `id`, so that
    /// the cell splits along its longer side.
    ///
    /// This is [`Side::Below`] if the cell is higher than it is wide, and
    /// [`Side::Right`] otherwise. `room` is the size of the window.
    pub fn longer_side(&self, id: EntityId, room: Size<Pixels>) -> Side {
        let cells = self.cells(room);
        match cells.iter().find(|(block, _)| *block == id) {
            Some((_, bounds)) if bounds.size.height > bounds.size.width => Side::Below,
            _ => Side::Right,
        }
    }

    /// Returns the arrangement as JSON, for events and for the command
    /// `window.inspect`.
    ///
    /// `name` returns the name of a block. A split is an object with the key
    /// `row` or `column`, and an empty cell is `null`.
    pub fn to_json(&self, name: &impl Fn(EntityId) -> Option<String>) -> Value {
        match self {
            Node::Block(id) => json!(name(*id)),
            Node::Gap => Value::Null,
            Node::Split(axis, parts) => {
                let key = match axis {
                    Axis::Row => "row",
                    Axis::Column => "column",
                };
                let told: Vec<Value> = parts.iter().map(|part| part.node.to_json(name)).collect();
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
