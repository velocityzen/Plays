use std::collections::BTreeSet;

use gpui::{Entity, EntityId, TestAppContext, VisualTestContext};
use hegel::TestCase;
use hegel::generators as gs;

use super::*;
use crate::player_window::PlayerWindowHandle;
use crate::player_window::arrangement::{Node, Side};
use crate::testing::{self, fixture, wait_until};

/// What the blocks are in: their order, the grid as it was arranged by
/// hand, and those that float, the lowest first.
type State = (Vec<EntityId>, Option<Node>, Vec<Float>);

fn state(window: PlayerWindowHandle, cx: &VisualTestContext) -> State {
    window
        .read_with(cx, |player_window, _| {
            (
                player_window.block_ids(),
                player_window.arranged.clone(),
                player_window.floating.clone(),
            )
        })
        .unwrap()
}

/// Each block's once in the grid or floating, one at least in the grid,
/// those in it first; arranged by hand, all in it are; and each that
/// floats is where a window has room.
#[track_caller]
fn holds((order, arranged, floating): &State, blocks: &BTreeSet<EntityId>) {
    assert_eq!(order.len(), blocks.len(), "none twice");
    assert_eq!(&order.iter().copied().collect::<BTreeSet<_>>(), blocks);
    let floats: BTreeSet<EntityId> = floating.iter().map(|float| float.id).collect();
    assert_eq!(floats.len(), floating.len(), "none twice");
    let in_grid = order.len() - floats.len();
    assert!(in_grid >= 1, "none in the grid");
    let (grid, over) = order.split_at(in_grid);
    assert!(over.iter().all(|id| floats.contains(id)), "{order:?}");
    if let Some(arranged) = arranged {
        assert_eq!(arranged.blocks(), grid);
    }
    for Float { frame, .. } in floating {
        assert!((0. ..=100.).contains(&frame.x) && (0. ..=100.).contains(&frame.y));
    }
}

/// Blocks floated, put back, moved about, swapped, clicked and closed, in
/// any order: none is lost or shown twice, and one's always under those
/// that float. One floated and put straight back leaves all as it was.
#[hegel::test(test_cases = 60)]
fn whatever_is_done_each_block_shows_once(tc: TestCase) {
    let cx = &mut TestAppContext::single();
    let (window, mut cx) = testing::start(cx);
    let count = tc.draw(gs::integers::<usize>().min_value(2).max_value(5));
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("tone.m4a"); count], cx);
        })
        .unwrap();
    wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, _| player_window.blocks.len() == count)
            .unwrap()
    });
    let mut blocks: BTreeSet<EntityId> = state(window, &cx).0.into_iter().collect();
    let sides = [Side::Left, Side::Right, Side::Above, Side::Below];
    let ways = [Toward::Left, Toward::Right, Toward::Up, Toward::Down];

    for _ in 0..tc.draw(gs::integers::<usize>().max_value(30)) {
        let was = state(window, &cx);
        let any = || tc.draw(gs::sampled_from(was.0.clone()));
        let (id, other) = (any(), any());
        let step = tc.draw(gs::integers::<u8>().max_value(9));
        let (side, toward) = (
            tc.draw(gs::sampled_from(sides.to_vec())),
            tc.draw(gs::sampled_from(ways.to_vec())),
        );
        let place = tc.draw(gs::integers::<usize>().max_value(5));
        window
            .update(&mut cx, |player_window, _, cx| match step {
                0 | 1 => {
                    let floats = player_window.float_block(id, |_| {}, cx);
                    assert_eq!(floats, blocks.len() > 1);
                }
                2 => player_window.dock_block(id, cx),
                3 => player_window.swap_blocks(id, other, cx),
                4 => player_window.place_block(id, other, side, cx),
                5 => player_window.move_block_to(id, place, cx),
                6 => {
                    player_window.bring_block(id, cx);
                    player_window.move_front_block(toward, cx);
                }
                7 => player_window.press_block(id, cx),
                8 if blocks.len() > 1 => {
                    player_window.close(id, cx);
                    blocks.remove(&id);
                }
                // One the grid doesn't need, there and back.
                _ => {
                    let grid = player_window.grid_ids();
                    if grid.len() > 1 && grid.contains(&id) {
                        player_window.float_block(id, |_| {}, cx);
                        assert!(player_window.floats(id));
                        player_window.dock_block(id, cx);
                    }
                }
            })
            .unwrap();
        let now = state(window, &cx);
        holds(&now, &blocks);
        if step == 9 {
            assert_eq!(now, was, "floated and put back");
        }
        let laid_out = window
            .read_with(&cx, |player_window, cx| {
                let blocks = player_window.blocks.iter().map(Entity::entity_id);
                let grid: Vec<EntityId> = blocks.filter(|&id| !player_window.floats(id)).collect();
                (player_window.arrangement(cx).unwrap().blocks(), grid)
            })
            .unwrap();
        assert_eq!(laid_out.0, laid_out.1, "the grid draws those in it alone");
    }
}
