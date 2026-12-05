use gpui::{Entity, TestAppContext, VisualTestContext};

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
        .map(|block| view_of(window, block, cx).read_with(cx, |view, _| view.renders))
        .collect()
}

#[gpui::test]
fn a_paused_block_isnt_drawn_again_for_the_frames_of_one_playing_beside_it(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip.mp4"], true);
    let blocks = window
        .read_with(&cx, |player_window, _| player_window.blocks.clone())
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
