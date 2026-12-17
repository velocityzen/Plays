use gpui::{Bounds, Entity, EntityId, Pixels, TestAppContext, VisualTestContext, point, px};

use super::super::arrangement::Side;
use super::super::tests::{next_frame, open, run_on_block, settle};
use crate::block::Block;
use crate::player_window::PlayerWindowHandle;
use crate::testing::{self, view_of};

/// How many times each of `blocks` has been rendered.
fn renders(
    window: PlayerWindowHandle,
    blocks: &[Entity<Block>],
    cx: &VisualTestContext,
) -> Vec<usize> {
    blocks
        .iter()
        .map(|block| view_of(window, block, cx).read_with(cx, |view, _| view.hooks.renders))
        .collect()
}

#[gpui::test]
fn a_paused_block_isnt_drawn_again_for_the_frames_of_one_playing_beside_it(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip.mp4"], true);
    let blocks = window
        .read_with(&cx, |player_window, _| player_window.blocks().to_vec())
        .unwrap();
    let (playing, paused) = (&blocks[0], &blocks[1]);
    run_on_block(playing, "block.playback.loop.on", &mut cx);
    run_on_block(paused, "block.playback.pause", &mut cx);
    assert!(settle(window, paused, &mut cx), "the paused block rests");

    let before = renders(window, &blocks, &cx);
    for frame in 0..10 {
        assert!(
            next_frame(&mut cx),
            "the playing block asks for frame {frame}"
        );
    }
    let after = renders(window, &blocks, &cx);
    assert!(
        after[0] >= before[0] + 10,
        "the playing block is drawn each frame: {before:?}, then {after:?}"
    );
    assert_eq!(after[1], before[1], "the paused one isn't");

    // It's drawn again once it changes.
    paused.update(&mut cx, |block, cx| block.note("Here", cx));
    next_frame(&mut cx);
    assert!(renders(window, &blocks, &cx)[1] > after[1]);
}

/// Where the first `count` blocks are drawn, all together: from the
/// leftmost's left and the topmost's top to the rightmost's right and the
/// lowest's bottom.
fn drawn_over(count: usize, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    let cells = ["block-0", "block-1", "block-2"][..count]
        .iter()
        .map(|&block| testing::find(cx, block))
        .collect::<Vec<_>>();
    let most = |edge: fn(&Bounds<Pixels>) -> Pixels, pick: fn(Pixels, Pixels) -> Pixels| {
        cells.iter().map(edge).reduce(pick).unwrap()
    };
    Bounds::from_corners(
        point(
            most(Bounds::left, Pixels::min),
            most(Bounds::top, Pixels::min),
        ),
        point(
            most(Bounds::right, Pixels::max),
            most(Bounds::bottom, Pixels::max),
        ),
    )
}

/// Blocks moved about, each dropped beside another over and over, side by
/// side and one over another, fill the window between them however many
/// times their cells are halved, as they did in rows: their shares wore
/// down to less than the whole as they were moved, and they were drawn
/// only that far.
#[gpui::test]
fn blocks_moved_about_fill_the_window_between_them(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(
        window,
        &mut cx,
        &["clip.mp4", "clip.mp4", "clip.mp4"],
        false,
    );
    let whole = drawn_over(3, &mut cx);
    let ids: Vec<EntityId> = window
        .read_with(&cx, |player_window, _| {
            player_window
                .blocks()
                .iter()
                .map(Entity::entity_id)
                .collect()
        })
        .unwrap();
    let [a, b, c] = ids[..] else {
        panic!("three blocks");
    };
    let near = |x: Pixels, y: Pixels| (x - y).abs() <= px(1.);
    let fills = |drawn: Bounds<Pixels>| {
        near(drawn.left(), whole.left())
            && near(drawn.top(), whole.top())
            && near(drawn.right(), whole.right())
            && near(drawn.bottom(), whole.bottom())
    };
    for side in [Side::Right, Side::Below] {
        for (moved, (id, beside)) in [(a, b), (c, a), (b, c), (a, b), (c, a)]
            .into_iter()
            .enumerate()
        {
            window
                .update(&mut cx, |player_window, _, cx| {
                    player_window.place_block(id, beside, side, cx)
                })
                .unwrap();
            let drawn = drawn_over(3, &mut cx);
            assert!(
                fills(drawn),
                "{side:?}, move {moved}: {drawn:?} of {whole:?}"
            );
        }
    }
}

/// Two blocks left beside each other, once the block taking most of the
/// room beside them is closed, fill the window between them: they took
/// only the shares they had, as little as a tenth of it.
#[gpui::test]
fn blocks_left_once_one_beside_them_is_closed_fill_the_window(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(
        window,
        &mut cx,
        &["clip.mp4", "clip.mp4", "clip.mp4"],
        false,
    );
    let whole = drawn_over(3, &mut cx);
    let ids: Vec<EntityId> = window
        .read_with(&cx, |player_window, _| {
            player_window
                .blocks()
                .iter()
                .map(Entity::entity_id)
                .collect()
        })
        .unwrap();
    let [a, b, c] = ids[..] else {
        panic!("three blocks");
    };
    // a, then b and c halving less and less of the room beside it.
    let moves = [(b, a), (c, b), (c, b), (c, b), (c, b)];
    for (id, beside) in moves {
        window
            .update(&mut cx, |player_window, _, cx| {
                player_window.place_block(id, beside, Side::Right, cx)
            })
            .unwrap();
    }
    window
        .update(&mut cx, |player_window, _, cx| player_window.close(a, cx))
        .unwrap();
    cx.run_until_parked();
    let drawn = drawn_over(2, &mut cx);
    let near = |x: Pixels, y: Pixels| (x - y).abs() <= px(1.);
    assert!(
        near(drawn.left(), whole.left()) && near(drawn.right(), whole.right()),
        "{drawn:?} of {whole:?}"
    );
    assert!(near(drawn.top(), whole.top()) && near(drawn.bottom(), whole.bottom()));
}
