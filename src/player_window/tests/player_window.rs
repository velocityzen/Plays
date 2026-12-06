//! A player window's blocks as Settings change.

use gpui::{Entity, TestAppContext, VisualTestContext};

use super::open;
use crate::block::Block;
use crate::player_window::{PlayerWindow, PlayerWindowHandle};
use crate::settings::{Settings, VideoFit};
use crate::testing;
use crate::ui::theme::layout::WINDOW_SIZE;

fn blocks(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<Entity<Block>> {
    window
        .read_with(cx, |player_window, _| player_window.players())
        .unwrap()
}

fn fits(blocks: &[Entity<Block>], cx: &VisualTestContext) -> Vec<VideoFit> {
    blocks
        .iter()
        .map(|block| block.read_with(cx, |view, _| view.fit()))
        .collect()
}

fn change(cx: &mut VisualTestContext, change: impl FnOnce(&mut Settings)) {
    cx.update(|_, cx| Settings::update(cx, false, change));
    cx.run_until_parked();
}

/// Some setting other than how blocks fit.
fn another(settings: &mut Settings) {
    settings.chapter_marks = !settings.chapter_marks;
}

#[gpui::test]
fn blocks_fit_again_as_settings_say_once_that_changes(cx: &mut TestAppContext) {
    use VideoFit::{Contain, Cover};

    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-subs.mkv"], false);
    let both = blocks(window, &cx);
    both[0].update(&mut cx, |view, cx| view.set_fit(Cover, cx));
    change(&mut cx, another);
    assert_eq!(fits(&both, &cx), [Cover, Contain], "each its own");

    change(&mut cx, |s| s.video_fit = Cover);
    assert_eq!(fits(&both, &cx), [Cover, Cover]);
    both[1].update(&mut cx, |view, cx| view.set_fit(Contain, cx));
    change(&mut cx, another);
    assert_eq!(fits(&both, &cx), [Cover, Contain], "each its own again");
    change(&mut cx, |s| s.video_fit = Contain);
    assert_eq!(fits(&both, &cx), [Contain, Contain]);

    // A window opened since starts from Settings as they are.
    change(&mut cx, |s| s.video_fit = Cover);
    let later =
        TestAppContext::update(&cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap();
    open(later, &mut cx, &["clip.mp4"], false);
    let one = blocks(later, &cx);
    one[0].update(&mut cx, |view, cx| view.set_fit(Contain, cx));
    change(&mut cx, another);
    assert_eq!(fits(&one, &cx), [Contain], "its own");
}
