use gpui::{EntityId, Pixels, Size, px, size};
use hegel::TestCase;
use hegel::generators as gs;

use super::*;

/// Whether no block of `node` laid out in `room` is narrower than the
/// room's width shared among its blocks, nor shorter than its height so.
fn no_slivers(node: &Node, room: Size<Pixels>) -> bool {
    let count = node.blocks().len() as f32;
    let (least_wide, least_high) = (
        f32::from(room.width) / count - 1e-3,
        f32::from(room.height) / count - 1e-3,
    );
    node.cells(room).iter().all(|(_, cell)| {
        f32::from(cell.size.width) >= least_wide && f32::from(cell.size.height) >= least_high
    })
}

/// Blocks in a grid, moved about by hand any number of times, each taken
/// out and put on any side of another, and any of them let go of: none is
/// ever narrower than the room shared among them all, nor shorter, however
/// often its cell's split; and what's left fills the room.
#[hegel::test(test_cases = 60)]
fn blocks_moved_about_any_number_of_times_never_wear_down_to_slivers(tc: TestCase) {
    let room: Size<Pixels> = size(px(1920.), px(1080.));
    let count = tc.draw(gs::integers::<u64>().min_value(2).max_value(6));
    let ids: Vec<EntityId> = (1..=count).map(EntityId::from).collect();
    let columns = tc.draw(gs::integers::<usize>().min_value(1).max_value(4));
    let mut node = Node::grid(&ids, columns)
        .and_then(Node::without_gaps)
        .unwrap();
    let sides = [Side::Left, Side::Right, Side::Above, Side::Below];
    let pick = |tc: &TestCase, of: usize| tc.draw(gs::integers::<usize>().max_value(of - 1));
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(1000)) {
        let blocks = node.blocks();
        let id = blocks[pick(&tc, blocks.len())];
        if blocks.len() > 2 && tc.draw(gs::integers::<u8>().max_value(20)) == 0 {
            node = node.without(id).unwrap();
            assert!(no_slivers(&node, room), "{node:?}");
            continue;
        }
        let beside = blocks[pick(&tc, blocks.len())];
        if id == beside {
            continue;
        }
        let side = sides[pick(&tc, sides.len())];
        node = node.without(id).unwrap().with(id, beside, side);
        assert!(no_slivers(&node, room), "{node:?}");
    }
    let area: f32 = node
        .cells(room)
        .iter()
        .map(|(_, cell)| f32::from(cell.size.width) * f32::from(cell.size.height))
        .sum();
    let whole = f32::from(room.width) * f32::from(room.height);
    assert!((area - whole).abs() < whole * 1e-3, "{area} of {whole}");
}

/// Blocks moved about by hand, in a room of any size: read, each block
/// comes once. None starts a pixel or more above the one read before it,
/// and one level with it, within a pixel, is to its right.
#[hegel::test(test_cases = 100)]
fn blocks_moved_about_are_read_row_by_row_each_row_from_the_left(tc: TestCase) {
    let length = |tc: &TestCase| {
        let points = tc.draw(gs::integers::<u16>().min_value(200).max_value(4000));
        px(f32::from(points))
    };
    let room: Size<Pixels> = size(length(&tc), length(&tc));
    let count = tc.draw(gs::integers::<u64>().min_value(1).max_value(9));
    let ids: Vec<EntityId> = (1..=count).map(EntityId::from).collect();
    let columns = tc.draw(gs::integers::<usize>().min_value(1).max_value(4));
    let mut node = Node::grid(&ids, columns)
        .and_then(Node::without_gaps)
        .unwrap();
    let sides = [Side::Left, Side::Right, Side::Above, Side::Below];
    let pick = |tc: &TestCase, of: usize| tc.draw(gs::integers::<usize>().max_value(of - 1));
    for _ in 0..tc.draw(gs::integers::<usize>().max_value(20)) {
        let (id, beside) = (ids[pick(&tc, ids.len())], ids[pick(&tc, ids.len())]);
        if id != beside {
            let side = sides[pick(&tc, sides.len())];
            node = node.without(id).unwrap().with(id, beside, side);
        }
    }

    let read = node.reading_order(room);
    let mut sorted = read.clone();
    sorted.sort();
    assert_eq!(sorted, ids, "each once: {node:?}");
    let cells = node.cells(room);
    let cell = |id| cells.iter().find(|&&(block, _)| block == id).unwrap().1;
    for pair in read.windows(2) {
        let (before, after) = (cell(pair[0]), cell(pair[1]));
        assert!(
            after.top() > before.top() - px(1.),
            "{after:?} above {before:?} in {node:?}"
        );
        if after.top() < before.top() + px(1.) {
            assert!(
                after.left() > before.left(),
                "{after:?} left of {before:?} in {node:?}"
            );
        }
    }
}
