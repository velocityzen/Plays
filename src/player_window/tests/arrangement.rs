use gpui::{Bounds, EntityId, Pixels, point, px, size};
use serde_json::json;

use super::*;

/// Blocks a, b, c, d and e.
fn blocks() -> [EntityId; 5] {
    [1, 2, 3, 4, 5].map(EntityId::from)
}

/// A window 800 by 600.
fn room() -> Size<Pixels> {
    size(px(800.), px(600.))
}

/// As `Node::to_json` tells `node`: each block by its letter.
fn told(node: &Node) -> serde_json::Value {
    let letters = blocks();
    node.to_json(&|id| {
        let at = letters.iter().position(|&block| block == id)?;
        Some(["a", "b", "c", "d", "e"][at].to_owned())
    })
}

/// Where each block of `node` is in `room`, as x, y, width and height.
fn cells(node: &Node) -> Vec<(EntityId, [f32; 4])> {
    node.cells(room())
        .into_iter()
        .map(|(id, bounds): (EntityId, Bounds<Pixels>)| {
            let [x, y, w, h] = [
                bounds.left(),
                bounds.top(),
                bounds.size.width,
                bounds.size.height,
            ]
            .map(f32::from);
            (id, [x, y, w, h])
        })
        .collect()
}

/// `cells`, to the pixel.
fn rounded(node: &Node) -> Vec<(EntityId, [f32; 4])> {
    cells(node)
        .into_iter()
        .map(|(id, cell)| (id, cell.map(f32::round)))
        .collect()
}

#[test]
fn a_grid_is_rows_of_its_columns_room_left_in_the_last() {
    let [a, b, c, d, e] = blocks();
    let grid = Node::grid(&[a, b, c, d, e], 3).unwrap();
    assert_eq!(
        told(&grid),
        json!({"column": [{"row": ["a", "b", "c"]}, {"row": ["d", "e", null]}]})
    );
    assert_eq!(grid.blocks(), [a, b, c, d, e]);
    assert_eq!(
        told(&Node::grid(&[a, b], 2).unwrap()),
        json!({"row": ["a", "b"]})
    );
    assert_eq!(told(&Node::grid(&[a], 1).unwrap()), json!("a"));
    assert_eq!(Node::grid(&[], 2), None);

    // Arranged by hand, the room left goes to those beside it.
    let arranged = grid.without_gaps().unwrap();
    assert_eq!(
        told(&arranged),
        json!({"column": [{"row": ["a", "b", "c"]}, {"row": ["d", "e"]}]})
    );
    assert_eq!(cells(&arranged)[4], (e, [400., 300., 400., 300.]));
}

#[test]
fn a_block_beside_another_splits_its_cell_on_that_side() {
    let [a, b, ..] = blocks();
    let alone = || Node::Block(a);
    for (side, arranged) in [
        (Side::Left, json!({"row": ["b", "a"]})),
        (Side::Right, json!({"row": ["a", "b"]})),
        (Side::Above, json!({"column": ["b", "a"]})),
        (Side::Below, json!({"column": ["a", "b"]})),
    ] {
        assert_eq!(told(&alone().with(b, a, side)), arranged, "{side:?}");
    }
    // Beside a block not there, nothing changes.
    assert_eq!(alone().with(b, b, Side::Left), alone());
}

#[test]
fn beside_one_split_the_same_way_its_parts_share_the_room_evenly() {
    let [a, b, c, ..] = blocks();
    let row = Node::Block(a)
        .with(b, a, Side::Right)
        .with(c, a, Side::Right);
    assert_eq!(told(&row), json!({"row": ["a", "c", "b"]}));
    assert_eq!(
        rounded(&row),
        [
            (a, [0., 0., 267., 600.]),
            (c, [267., 0., 267., 600.]),
            (b, [533., 0., 267., 600.]),
        ]
    );
}

#[test]
fn one_tall_block_beside_two_stacked() {
    let [a, b, c, ..] = blocks();
    let arranged = Node::Block(a)
        .with(b, a, Side::Right)
        .with(c, b, Side::Below);
    assert_eq!(
        told(&arranged),
        json!({"row": ["a", {"column": ["b", "c"]}]})
    );
    assert_eq!(
        cells(&arranged),
        [
            (a, [0., 0., 400., 600.]),
            (b, [400., 0., 400., 300.]),
            (c, [400., 300., 400., 300.]),
        ]
    );
    assert_eq!(arranged.blocks(), [a, b, c]);
}

#[test]
fn each_block_has_a_cell_as_big_as_every_other_s_at_least() {
    let [a, b, c, d, _] = blocks();
    let arranged = Node::Block(a)
        .with(b, a, Side::Right)
        .with(c, b, Side::Below)
        .with(d, c, Side::Right);
    assert_eq!(
        told(&arranged),
        json!({"row": ["a", {"column": ["b", {"row": ["c", "d"]}]}]})
    );
    // Three cells across and two down: b spans two across, a two down.
    assert_eq!(
        rounded(&arranged),
        [
            (a, [0., 0., 267., 600.]),
            (b, [267., 0., 533., 300.]),
            (c, [267., 300., 267., 300.]),
            (d, [533., 300., 267., 300.]),
        ]
    );
}

#[test]
fn a_block_taken_out_leaves_its_room_to_the_rest_each_a_cell_as_big() {
    let [a, b, c, d, _] = blocks();
    let arranged = Node::Block(a)
        .with(b, a, Side::Right)
        .with(c, b, Side::Below)
        .with(d, c, Side::Right);

    // Its split gone, the one left takes its place, and splits the same
    // way as the one they're in join it, the row shared evenly.
    let without_b = arranged.clone().without(b).unwrap();
    assert_eq!(told(&without_b), json!({"row": ["a", "c", "d"]}));
    assert_eq!(
        rounded(&without_b),
        [
            (a, [0., 0., 267., 600.]),
            (c, [267., 0., 267., 600.]),
            (d, [533., 0., 267., 600.]),
        ]
    );
    let without_a = arranged.clone().without(a).unwrap();
    assert_eq!(
        told(&without_a),
        json!({"column": ["b", {"row": ["c", "d"]}]})
    );
    assert_eq!(
        rounded(&without_a),
        [
            (b, [0., 0., 800., 300.]),
            (c, [0., 300., 400., 300.]),
            (d, [400., 300., 400., 300.]),
        ]
    );
    assert_eq!(arranged.clone().without(EntityId::from(9)), Some(arranged));
    assert_eq!(Node::Block(a).without(a), None);
}

/// Blocks put beside one and taken out again, over and over, as the
/// report of blocks worn to slivers had them: each gets its cell back.
#[test]
fn blocks_shuffled_about_never_wear_down_to_slivers() {
    let [a, b, c, ..] = blocks();
    let mut row = Node::Block(a).with(b, a, Side::Right);
    for _ in 0..10 {
        row = row.with(c, b, Side::Right).without(c).unwrap();
        row = row.with(c, a, Side::Below).without(c).unwrap();
    }
    assert_eq!(
        rounded(&row),
        [(a, [0., 0., 400., 600.]), (b, [400., 0., 400., 600.])]
    );
    let row = row.with(c, b, Side::Right);
    assert_eq!(
        rounded(&row),
        [
            (a, [0., 0., 267., 600.]),
            (b, [267., 0., 267., 600.]),
            (c, [533., 0., 267., 600.]),
        ]
    );
}

#[test]
fn blocks_swap_places_or_fill_them_in_another_order() {
    let [a, b, c, ..] = blocks();
    let arranged = Node::Block(a)
        .with(b, a, Side::Right)
        .with(c, b, Side::Below);
    assert_eq!(
        told(&arranged.clone().swapped(a, c)),
        json!({"row": ["c", {"column": ["b", "a"]}]})
    );
    assert_eq!(
        told(&arranged.refilled(&[b, c, a])),
        json!({"row": ["b", {"column": ["c", "a"]}]})
    );
}

#[test]
fn beside_a_block_is_the_one_past_its_edge_level_with_its_middle() {
    let [a, b, c, d, _] = blocks();
    // a | b
    //   | c
    // d   d
    let arranged = Node::Block(a)
        .with(b, a, Side::Right)
        .with(c, b, Side::Below)
        .with(d, a, Side::Below);
    assert_eq!(
        told(&arranged),
        json!({"row": [{"column": ["a", "d"]}, {"column": ["b", "c"]}]})
    );
    let from = |id, toward| arranged.neighbor(id, toward, room());
    // Where two meet level with its middle, the first.
    assert_eq!(from(a, Toward::Right), Some(b));
    assert_eq!(from(d, Toward::Right), Some(c));
    assert_eq!(from(c, Toward::Left), Some(d));
    assert_eq!(from(b, Toward::Down), Some(c));
    assert_eq!(from(c, Toward::Up), Some(b));
    assert_eq!(from(a, Toward::Left), None, "at the window's edge");
    assert_eq!(from(a, Toward::Up), None);
    assert_eq!(from(a, Toward::Next), None, "not by their order");
    assert_eq!(from(EntityId::from(9), Toward::Left), None);
}

/// From a block that floats, in no cell: the one just past its edge.
#[test]
fn past_the_edge_of_bounds_is_the_block_level_with_their_middle() {
    let [a, b, c, ..] = blocks();
    // a | b
    //   | c
    let arranged = Node::Block(a)
        .with(b, a, Side::Right)
        .with(c, b, Side::Below);
    let from = Bounds::new(point(px(200.), px(350.)), size(px(150.), px(200.)));
    let past = |from, toward| arranged.beyond(from, toward, room());
    // Over the left half's block, whose right edge is further: that block.
    assert_eq!(past(from, Toward::Right), Some(a));
    assert_eq!(past(from, Toward::Left), Some(a));
    let further = Bounds::new(from.origin, size(px(300.), px(200.)));
    assert_eq!(
        past(further, Toward::Right),
        Some(c),
        "its middle's below b"
    );
    assert_eq!(past(further, Toward::Up), Some(a));
    let higher = Bounds::new(point(px(300.), px(0.)), size(px(200.), px(100.)));
    assert_eq!(past(higher, Toward::Right), Some(b));
    assert_eq!(past(higher, Toward::Up), None, "at the window's edge");
    let whole = Bounds::new(point(px(0.), px(0.)), room());
    for toward in [Toward::Left, Toward::Right, Toward::Up, Toward::Down] {
        assert_eq!(past(whole, toward), None, "{toward:?}");
    }
    assert_eq!(past(from, Toward::Next), None, "not by their order");
}

#[test]
fn only_some_blocks_take_the_room_of_those_gone() {
    let [a, b, c, d, e] = blocks();
    let arranged = Node::Block(a)
        .with(b, a, Side::Right)
        .with(c, b, Side::Below)
        .with(d, a, Side::Below);
    let only = |ids: &[EntityId]| arranged.clone().only(&|id| ids.contains(&id));
    assert_eq!(only(&[a, b, c, d, e]), Some(arranged.clone()), "as it was");
    assert_eq!(
        told(&only(&[a, c, d]).unwrap()),
        json!({"row": [{"column": ["a", "d"]}, "c"]})
    );
    assert_eq!(told(&only(&[b, c]).unwrap()), json!({"column": ["b", "c"]}));
    assert_eq!(only(&[d]), Some(Node::Block(d)));
    assert_eq!(only(&[e]), None);
}

#[test]
fn blocks_are_read_row_by_row_from_the_top_each_row_from_the_left() {
    let [a, b, c, d, e] = blocks();
    // a | b
    // d | c
    let arranged = Node::Block(a)
        .with(b, a, Side::Right)
        .with(c, b, Side::Below)
        .with(d, a, Side::Below);
    assert_eq!(arranged.blocks(), [a, d, b, c], "their order");
    assert_eq!(arranged.reading_order(room()), [a, b, d, c]);
    // A tall block, then the two beside it from the top.
    let tall = Node::Block(a)
        .with(b, a, Side::Right)
        .with(c, b, Side::Below);
    assert_eq!(tall.reading_order(room()), [a, b, c]);
    let grid = Node::grid(&[a, b, c, d, e], 3).unwrap();
    assert_eq!(grid.reading_order(room()), [a, b, c, d, e]);
    assert_eq!(Node::Block(a).reading_order(room()), [a]);
}

#[test]
fn cells_laid_out_a_hair_apart_are_read_as_one_row() {
    // Fifths down the left. Down the right, a fifth over four fifths
    // split in four, which lays some of them out a hair off the left's:
    // 1 | 6
    // 2 | 7
    // 3 | 8
    // 4 | 9
    // 5 | 10
    let id = EntityId::from;
    let column = |parts: Vec<Part>| Node::Split(Axis::Column, parts);
    let blocks = |ids: std::ops::RangeInclusive<u64>| {
        ids.map(|n| Part::new(1., Node::Block(id(n))))
            .collect::<Vec<_>>()
    };
    let arranged = Node::Split(
        Axis::Row,
        vec![
            Part::new(1., column(blocks(1..=5))),
            Part::new(
                1.,
                column(vec![
                    Part::new(1., Node::Block(id(6))),
                    Part::new(4., column(blocks(7..=10))),
                ]),
            ),
        ],
    );
    let top = |n, room| {
        let cells: Vec<(EntityId, Bounds<Pixels>)> = arranged.cells(room);
        let (_, cell) = cells
            .into_iter()
            .find(|&(block, _)| block == id(n))
            .unwrap();
        cell.top()
    };
    let rooms: Vec<Size<Pixels>> = (200..400)
        .map(|height| size(px(800.), px(height as f32)))
        .collect();
    assert!(
        rooms.iter().any(|&room| top(4, room) > top(9, room)),
        "the left one a hair lower in some room"
    );
    let read: Vec<EntityId> = [1, 6, 2, 7, 3, 8, 4, 9, 5, 10].map(id).into();
    for room in rooms {
        assert_eq!(arranged.reading_order(room), read, "{room:?}");
    }
}

#[test]
fn a_cell_splits_along_its_longer_side() {
    let [a, b, c, ..] = blocks();
    let row = Node::Block(a).with(b, a, Side::Right);
    // 400 by 600: taller.
    assert_eq!(row.longer_side(b, room()), Side::Below);
    let column = Node::Block(a).with(c, a, Side::Below);
    // 800 by 300: wider.
    assert_eq!(column.longer_side(c, room()), Side::Right);
    assert_eq!(Node::Block(a).longer_side(a, room()), Side::Right);
}

#[test]
fn a_block_dropped_near_an_edge_goes_on_that_side_else_in_its_place() {
    let bounds = Bounds::new(point(px(100.), px(100.)), size(px(400.), px(200.)));
    let at = |x: f32, y: f32| Side::at(point(px(x), px(y)), bounds);
    assert_eq!(at(110., 200.), Some(Side::Left));
    assert_eq!(at(490., 200.), Some(Side::Right));
    assert_eq!(at(300., 110.), Some(Side::Above));
    assert_eq!(at(300., 290.), Some(Side::Below));
    assert_eq!(at(300., 200.), None, "the middle");
    // Within a quarter of the way across, and the nearest of two.
    assert_eq!(at(199., 200.), Some(Side::Left));
    assert_eq!(at(201., 200.), None);
    assert_eq!(at(130., 110.), Some(Side::Above));
    assert_eq!(at(110., 120.), Some(Side::Left));
    // Outside it, at its nearest edge.
    assert_eq!(at(50., 200.), Some(Side::Left));
}

#[test]
fn sides_go_by_their_names() {
    for (side, name) in Side::NAMED {
        assert_eq!(Side::named(name), Some(side));
    }
    assert_eq!(Side::named("middle"), None);
}
