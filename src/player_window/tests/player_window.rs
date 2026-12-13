//! A player window's blocks as Settings change, and where its traffic
//! lights go.

use std::f32::consts::FRAC_1_SQRT_2;

use gpui::{Bounds, Entity, TestAppContext, VisualTestContext, point, px};

use super::open;
use crate::block::Block;
use crate::player_window::{PlayerWindow, PlayerWindowHandle};
use crate::settings::{Deblocking, Save, Settings, Upscaling, VideoFit};
use crate::testing::{self, find};
use crate::ui::theme::controls;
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
    cx.update(|_, cx| Settings::update(cx, Save::Later, change));
    cx.run_until_parked();
}

/// Some setting other than how blocks fit.
fn another(settings: &mut Settings) {
    settings.chapter_marks = !settings.chapter_marks;
}

#[gpui::test]
fn blocks_fit_again_as_settings_say_once_that_changes(cx: &mut TestAppContext) {
    use VideoFit::{Fill, Fit};

    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-subs.mkv"], false);
    let both = blocks(window, &cx);
    both[0].update(&mut cx, |view, cx| view.set_fit(Fill, cx));
    change(&mut cx, another);
    assert_eq!(fits(&both, &cx), [Fill, Fit], "each its own");

    change(&mut cx, |s| s.video_fit = Fill);
    assert_eq!(fits(&both, &cx), [Fill, Fill]);
    both[1].update(&mut cx, |view, cx| view.set_fit(Fit, cx));
    change(&mut cx, another);
    assert_eq!(fits(&both, &cx), [Fill, Fit], "each its own again");
    change(&mut cx, |s| s.video_fit = Fit);
    assert_eq!(fits(&both, &cx), [Fit, Fit]);

    // A window opened since starts from Settings as they are.
    change(&mut cx, |s| s.video_fit = Fill);
    let later =
        TestAppContext::update(&cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap();
    open(later, &mut cx, &["clip.mp4"], false);
    let one = blocks(later, &cx);
    one[0].update(&mut cx, |view, cx| view.set_fit(Fit, cx));
    change(&mut cx, another);
    assert_eq!(fits(&one, &cx), [Fit], "its own");
}

/// How each block filters its frames: whether it deinterlaces, and how
/// it deblocks.
fn filtering(blocks: &[Entity<Block>], cx: &VisualTestContext) -> Vec<(bool, Deblocking)> {
    blocks
        .iter()
        .map(|block| block.read_with(cx, |view, _| (view.deinterlaces(), view.deblocking())))
        .collect()
}

#[gpui::test]
fn blocks_filter_again_as_settings_say_once_that_changes(cx: &mut TestAppContext) {
    use Deblocking::{Light, Off, Strong};

    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-subs.mkv"], false);
    let both = blocks(window, &cx);
    assert_eq!(
        filtering(&both, &cx),
        [(false, Off), (false, Off)],
        "as Settings start them"
    );
    both[0].update(&mut cx, |view, cx| view.turn_deinterlace(|_| true, cx));
    both[0].update(&mut cx, |view, cx| view.set_deblocking(Strong, cx));
    change(&mut cx, another);
    assert_eq!(
        filtering(&both, &cx),
        [(true, Strong), (false, Off)],
        "each its own"
    );

    change(&mut cx, |s| s.deblocking = Light);
    assert_eq!(filtering(&both, &cx), [(true, Light), (false, Light)]);
    change(&mut cx, |s| s.deinterlace = true);
    assert_eq!(filtering(&both, &cx), [(true, Light), (true, Light)]);
    let reels = both[1].read_with(&cx, |view, _| view.reels());
    assert!(!reels, "quietly");
    both[1].update(&mut cx, |view, cx| view.turn_deinterlace(|_| false, cx));
    change(&mut cx, another);
    assert_eq!(
        filtering(&both, &cx),
        [(true, Light), (false, Light)],
        "each its own again"
    );

    // A window opened since starts from Settings as they are.
    let later =
        TestAppContext::update(&cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap();
    open(later, &mut cx, &["clip.mp4"], false);
    let one = blocks(later, &cx);
    assert_eq!(filtering(&one, &cx), [(true, Light)]);
    one[0].update(&mut cx, |view, cx| view.set_deblocking(Off, cx));
    change(&mut cx, another);
    assert_eq!(filtering(&one, &cx), [(true, Off)], "its own");
}

/// Whether each block's player previews frames over the seek bar.
fn previewing(blocks: &[Entity<Block>], cx: &VisualTestContext) -> Vec<bool> {
    blocks
        .iter()
        .map(|block| block.read_with(cx, |view, _| view.player().previews().is_some()))
        .collect()
}

#[gpui::test]
fn blocks_preview_frames_over_the_seek_bar_only_while_settings_say(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-subs.mkv"], true);
    let both = blocks(window, &cx);
    assert_eq!(
        previewing(&both, &cx),
        [true, true],
        "as Settings start them"
    );
    change(&mut cx, |s| s.seek_preview = false);
    assert_eq!(previewing(&both, &cx), [false, false], "off as they play");
    change(&mut cx, another);
    assert_eq!(previewing(&both, &cx), [false, false], "off still");

    // A window opened since starts from Settings as they are.
    let later =
        TestAppContext::update(&cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap();
    open(later, &mut cx, &["clip.mp4"], false);
    let one = blocks(later, &cx);
    assert_eq!(previewing(&one, &cx), [false]);

    change(&mut cx, |s| s.seek_preview = true);
    assert_eq!(previewing(&both, &cx), [true, true], "on again");
    assert_eq!(previewing(&one, &cx), [true]);
}

fn upscalings(blocks: &[Entity<Block>], cx: &VisualTestContext) -> Vec<Upscaling> {
    blocks
        .iter()
        .map(|block| block.read_with(cx, |view, _| view.upscaling()))
        .collect()
}

#[gpui::test]
fn blocks_scale_up_again_as_settings_say_once_that_changes(cx: &mut TestAppContext) {
    use Upscaling::{Nearest, Sharp, Smooth};

    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-subs.mkv"], false);
    let both = blocks(window, &cx);
    assert_eq!(
        upscalings(&both, &cx),
        [Smooth, Smooth],
        "as Settings start them"
    );
    both[0].update(&mut cx, |view, cx| view.set_upscaling(Nearest, cx));
    change(&mut cx, another);
    assert_eq!(upscalings(&both, &cx), [Nearest, Smooth], "each its own");

    change(&mut cx, |s| s.upscaling = Sharp);
    assert_eq!(upscalings(&both, &cx), [Sharp, Sharp]);
    let reels = both[1].read_with(&cx, |view, _| view.reels());
    assert!(!reels, "quietly");
    both[1].update(&mut cx, |view, cx| view.set_upscaling(Smooth, cx));
    change(&mut cx, another);
    assert_eq!(
        upscalings(&both, &cx),
        [Sharp, Smooth],
        "each its own again"
    );

    // A window opened since starts from Settings as they are.
    let later =
        TestAppContext::update(&cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap();
    open(later, &mut cx, &["clip.mp4"], false);
    let one = blocks(later, &cx);
    assert_eq!(upscalings(&one, &cx), [Sharp]);
    one[0].update(&mut cx, |view, cx| view.set_upscaling(Nearest, cx));
    change(&mut cx, another);
    assert_eq!(upscalings(&one, &cx), [Nearest], "its own");
}

#[gpui::test]
fn the_traffic_lights_are_as_far_in_from_the_top_left_as_a_blocks_close_button_from_the_top_right(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    let options = PlayerWindow::options(None, Bounds::default(), false);
    let lights = (options.titlebar)
        .and_then(|titlebar| titlebar.traffic_light_position)
        .expect("traffic lights placed");
    // AppKit draws each circle a point under its button's top.
    let circles = lights + point(px(0.), px(1.));
    // From the block's corner, which is the window's but on Linux, where
    // the toolbar is over it.
    let block = find(&mut cx, "block-0");
    let close = find(&mut cx, "close");
    // The ✕ in the close button's icon: close.svg's cross, 16 of its 24
    // across and 3 thick, turned 45°, leaving the rest on its sides.
    let icon = controls::ICON[1];
    let margin = icon * ((24. - 19. * FRAC_1_SQRT_2) / 2. / 24.);
    let inset = (close.size.height - icon) / 2. + margin;
    let top = close.top() - block.top() + inset;
    let right = block.right() - close.right() + inset;
    // Where a line lands is rounded to the screen's pixels.
    assert!(
        (circles.y - top).abs() <= px(0.5),
        "{circles:?}: from the top, as the ✕ is, {top:?}"
    );
    assert!(
        (circles.x - right).abs() <= px(0.5),
        "{circles:?}: from the left, as the ✕ is from the right, {right:?}"
    );
    // On macOS, where they are, what the block plays is named a little
    // after them, the three 60 across as AppKit draws them.
    if cfg!(target_os = "macos") {
        let names = find(&mut cx, "block-names");
        assert!(
            names.left() - block.left() >= lights.x + px(60. + 6.),
            "{names:?}"
        );
    }
}
