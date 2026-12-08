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

/// As `told` tells `node`: each block by its letter.
fn told(node: &Node) -> serde_json::Value {
    let letters = blocks();
    node.told(&|id| {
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
fn beside_one_split_the_same_way_it_halves_that_ones_share() {
    let [a, b, c, ..] = blocks();
    let row = Node::Block(a)
        .with(b, a, Side::Right)
        .with(c, a, Side::Right);
    assert_eq!(told(&row), json!({"row": ["a", "c", "b"]}));
    assert_eq!(
        cells(&row),
        [
            (a, [0., 0., 200., 600.]),
            (c, [200., 0., 200., 600.]),
            (b, [400., 0., 400., 600.]),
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
fn a_block_taken_out_leaves_its_room_to_those_beside_it() {
    let [a, b, c, d, _] = blocks();
    let arranged = Node::Block(a)
        .with(b, a, Side::Right)
        .with(c, b, Side::Below)
        .with(d, c, Side::Right);
    assert_eq!(
        told(&arranged),
        json!({"row": ["a", {"column": ["b", {"row": ["c", "d"]}]}]})
    );

    // Its split gone, the one left takes its place, and splits the same
    // way as the one they're in join it, as wide as they were.
    let without_b = arranged.clone().without(b).unwrap();
    assert_eq!(told(&without_b), json!({"row": ["a", "c", "d"]}));
    assert_eq!(
        cells(&without_b),
        [
            (a, [0., 0., 400., 600.]),
            (c, [400., 0., 200., 600.]),
            (d, [600., 0., 200., 600.]),
        ]
    );
    assert_eq!(
        told(&arranged.clone().without(a).unwrap()),
        json!({"column": ["b", {"row": ["c", "d"]}]})
    );
    assert_eq!(arranged.clone().without(EntityId::from(9)), Some(arranged));
    assert_eq!(Node::Block(a).without(a), None);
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
