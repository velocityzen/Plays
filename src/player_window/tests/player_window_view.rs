use gpui::{
    ExternalPaths, FileDropEvent, TestAppContext, VisualTestContext, WindowAppearance, point,
};

use super::super::tests::{in_front, next_frame, open, run_on_block, settle};
use crate::player_window::{PlayerWindow, PlayerWindowHandle};
use crate::testing::{self, press, view_of};
use crate::ui::theme::layout::WINDOW_SIZE;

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

/// Drop `paths` on the middle of `window` as the system does: dragged in,
/// then let go.
fn drop_on(window: PlayerWindowHandle, cx: &TestAppContext, paths: Vec<std::path::PathBuf>) {
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let size = cx.update(|window, _| window.viewport_size());
    let position = point(size.width / 2., size.height / 2.);
    let paths = ExternalPaths::for_test(paths);
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    cx.simulate_event(FileDropEvent::Submit { position });
    cx.run_until_parked();
}

#[gpui::test]
fn what_s_dropped_comes_in_front_its_window_and_plays_too(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    // Another window in front, then something else, as Finder is.
    let other = cx
        .update(|_, cx| PlayerWindow::open_window(WINDOW_SIZE, cx))
        .unwrap();
    other
        .update(&mut cx, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    let front = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| cx.active_window().map(|window| window.window_id()))
    };
    assert_eq!(front(&mut cx), Some(other.window_id()));
    let activations = cx.app_activations();

    drop_on(window, &cx, vec![testing::fixture("clip-ip.mkv")]);
    let opened = testing::wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, _| player_window.block_count() == 2)
            .unwrap()
    });
    assert!(opened, "what was dropped opened");
    assert_eq!(front(&mut cx), Some(window.window_id()));
    assert_eq!(cx.app_activations(), activations + 1);
    assert_eq!(in_front(window, &cx), Some(1));

    // Nothing to open: the window comes in front, its blocks as they were.
    other
        .update(&mut cx, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    let empty = crate::files::test_folder("dropped-nothing");
    std::fs::create_dir_all(&empty).unwrap();
    drop_on(window, &cx, vec![empty]);
    cx.run_until_parked();
    assert_eq!(front(&mut cx), Some(window.window_id()));
    assert_eq!(cx.app_activations(), activations + 2);
    assert_eq!(in_front(window, &cx), Some(1));
    assert_eq!(
        window
            .read_with(&cx, |player_window, _| player_window.block_count())
            .unwrap(),
        2
    );
}
