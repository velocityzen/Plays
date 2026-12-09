use gpui::{TestAppContext, WindowAppearance};

use super::super::tests::{next_frame, open, run_on_block, settle};
use crate::testing::{self, press, view_of};

#[gpui::test]
fn the_palette_over_a_playing_block_isnt_drawn_again_for_its_frames(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    let block = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    run_on_block(&block, "block.playback.loop.on", &mut cx);
    press(&mut cx, "secondary-shift-p");
    cx.run_until_parked();
    let palette = window
        .view()
        .read_with(&cx, |view, _| view.palette())
        .unwrap()
        .expect("the palette is up");
    next_frame(&mut cx);

    let before = palette.read_with(&cx, |palette, _| palette.renders);
    for frame in 0..10 {
        assert!(next_frame(&mut cx), "the block asks for frame {frame}");
    }
    assert_eq!(palette.read_with(&cx, |palette, _| palette.renders), before);

    // It's drawn again as it changes.
    cx.simulate_input("p");
    next_frame(&mut cx);
    assert!(palette.read_with(&cx, |palette, _| palette.renders) > before);
}

#[gpui::test]
fn a_block_resting_is_drawn_again_as_the_system_changes_its_look(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    let block = window
        .read_with(&cx, |player_window, _| player_window.blocks()[0].clone())
        .unwrap();
    run_on_block(&block, "block.playback.pause", &mut cx);
    assert!(settle(window, &block, &mut cx), "the block rests");
    let view = view_of(window, &block, &cx);
    let before = view.read_with(&cx, |view, _| view.renders);

    cx.simulate_appearance(WindowAppearance::Dark);
    cx.run_until_parked();
    assert!(view.read_with(&cx, |view, _| view.renders) > before);
}
