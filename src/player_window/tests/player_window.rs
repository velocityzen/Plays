//! A player window's blocks as Settings change, and where its traffic
//! lights go.

use gpui::{Bounds, Entity, TestAppContext, VisualTestContext, px};

use super::open;
use crate::block::Block;
use crate::player_window::{PlayerWindow, PlayerWindowHandle};
use crate::settings::{Debanding, Deblocking, Save, Settings, Upscaling, VideoFit};
use crate::testing::{self, find, fixture};
use media::hdr::ToneCurve;
use media::picture::Tone;
use ui::theme::layout::{TRAFFIC_LIGHTS, WINDOW_SIZE};

fn blocks(window: PlayerWindowHandle, cx: &VisualTestContext) -> Vec<Entity<Block>> {
    window
        .read_with(cx, |player_window, _| player_window.all_blocks())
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
    let reels = both[1].read_with(&cx, |view, _| view.shows_reel());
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

#[gpui::test]
fn blocks_deband_again_as_settings_say_once_that_changes(cx: &mut TestAppContext) {
    use Debanding::{Light, Off, Strong};

    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-subs.mkv"], false);
    let both = blocks(window, &cx);
    let debanding = |cx: &VisualTestContext| {
        [&both[0], &both[1]].map(|block| block.read_with(cx, |view, _| view.debanding()))
    };
    assert_eq!(debanding(&cx), [Off, Off], "as Settings start them");
    both[0].update(&mut cx, |view, cx| view.set_debanding(Strong, cx));
    change(&mut cx, another);
    assert_eq!(debanding(&cx), [Strong, Off], "each its own");
    change(&mut cx, |s| s.debanding = Light);
    assert_eq!(debanding(&cx), [Light, Light]);
    let reels = both[1].read_with(&cx, |view, _| view.shows_reel());
    assert!(!reels, "quietly");

    // A window opened since starts from Settings as they are.
    let later =
        TestAppContext::update(&cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap();
    open(later, &mut cx, &["clip.mp4"], false);
    let one = &blocks(later, &cx)[0];
    assert_eq!(one.read_with(&cx, |view, _| view.debanding()), Light);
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

fn volumes(blocks: &[Entity<Block>], cx: &VisualTestContext) -> Vec<f32> {
    blocks
        .iter()
        .map(|block| block.read_with(cx, |view, _| view.player().volume()))
        .collect()
}

/// A lower maximum turns down the blocks above it at once, and only those. A
/// higher one brings each back, unless its volume was set meanwhile.
#[gpui::test]
fn the_maximum_volume_holds_every_block_while_its_that_low(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-subs.mkv"], false);
    let both = blocks(window, &cx);
    both[0].update(&mut cx, |block, cx| block.set_volume_to(1.0, cx));
    both[1].update(&mut cx, |block, cx| block.set_volume_to(0.3, cx));
    assert_eq!(volumes(&both, &cx), [1.0, 0.3]);
    change(&mut cx, |s| s.max_volume = 0.5);
    assert_eq!(volumes(&both, &cx), [0.5, 0.3]);
    change(&mut cx, |s| s.max_volume = 0.1);
    assert_eq!(volumes(&both, &cx), [0.1, 0.1]);
    change(&mut cx, |s| s.max_volume = 2.0);
    assert_eq!(volumes(&both, &cx), [1.0, 0.3], "as they were");

    change(&mut cx, |s| s.max_volume = 0.5);
    both[0].update(&mut cx, |block, cx| block.set_volume_to(0.8, cx));
    both[1].update(&mut cx, |block, cx| block.change_volume(0.05, cx));
    assert_eq!(volumes(&both, &cx), [0.5, 0.35]);
    change(&mut cx, |s| s.max_volume = 2.0);
    assert_eq!(volumes(&both, &cx), [0.5, 0.35], "set meanwhile");

    // A window opened since starts its blocks no louder than it either.
    change(&mut cx, |s| {
        s.max_volume = 0.4;
        s.default_volume = 0.9;
    });
    let later =
        TestAppContext::update(&cx, |cx| PlayerWindow::open_window(WINDOW_SIZE, cx)).unwrap();
    open(later, &mut cx, &["clip.mp4"], false);
    assert_eq!(volumes(&blocks(later, &cx), &cx), [0.4]);
}

/// Another file in the block is held by the maximum as the one before was, and
/// comes back with it.
#[gpui::test]
fn the_maximum_volume_holds_the_next_file_too(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let one = blocks(window, &cx);
    change(&mut cx, |s| s.max_volume = 0.5);
    one[0].update(&mut cx, |block, cx| {
        block.play_instead(fixture("clip-opus.mkv"), cx)
    });
    cx.run_until_parked();
    assert_eq!(volumes(&one, &cx), [0.5]);
    one[0].update(&mut cx, |block, cx| block.change_volume(0.05, cx));
    assert_eq!(volumes(&one, &cx), [0.5], "no higher");
    change(&mut cx, |s| s.max_volume = 1.0);
    one[0].update(&mut cx, |block, cx| block.change_volume(0.05, cx));
    assert_eq!(volumes(&one, &cx), [0.55]);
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
    let reels = both[1].read_with(&cx, |view, _| view.shows_reel());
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
fn the_traffic_lights_are_level_with_a_blocks_buttons_and_as_far_in_as_in_other_windows(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    let options = PlayerWindow::options(None, Bounds::default(), false);
    assert!(
        !options.moved_by_title_bar,
        "Plays moves it, from a block's header and its buttons"
    );
    let lights = (options.titlebar)
        .and_then(|titlebar| titlebar.traffic_light_position)
        .expect("traffic lights placed");
    // AppKit draws each light 14 across, at its button's top left.
    let middle = lights.y + px(14.) / 2.;
    // From the block's top, which is the window's but on Linux, where the
    // toolbar is over it.
    let block = find(&mut cx, "block-0");
    for button in ["close", "maximize"] {
        let at = find(&mut cx, button);
        assert_eq!(
            at.center().y - block.top(),
            middle,
            "level with the {button} button: {at:?}"
        );
    }
    assert_eq!(lights.x, TRAFFIC_LIGHTS.x, "as far in as in Settings");
    // On macOS, where they are, what the block plays is named a little
    // after them, the three 60 across as AppKit draws them. Full screen
    // hides them, and the name goes back to the left.
    if cfg!(target_os = "macos") {
        let names = |cx: &mut VisualTestContext| find(cx, "block-names").left() - block.left();
        let after = names(&mut cx);
        assert!(after >= lights.x + px(60. + 6.), "{after:?}");
        cx.update(|window, _| window.toggle_fullscreen());
        let full_screen = names(&mut cx);
        assert!(full_screen < lights.x, "{full_screen:?}");
    }
}

fn tones(blocks: &[Entity<Block>], cx: &VisualTestContext) -> Vec<Tone> {
    blocks
        .iter()
        .map(|block| block.read_with(cx, |view, _| view.tone()))
        .collect()
}

/// And what a block was set to otherwise is left where another of the
/// settings that blocks start with changes.
#[gpui::test]
fn blocks_tone_map_again_as_settings_say_once_that_changes(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4", "clip-subs.mkv"], false);
    let both = blocks(window, &cx);
    let start = Settings::default().tone_mapping;
    let own = Tone::Curve(ToneCurve::Bt2390);
    let set = Tone::Curve(ToneCurve::DolbyStatic);
    both[0].update(&mut cx, |view, cx| view.set_tone_quietly(own, cx));
    change(&mut cx, |s| s.video_fit = VideoFit::Fill);
    assert_eq!(fits(&both, &cx), [VideoFit::Fill, VideoFit::Fill]);
    assert_eq!(tones(&both, &cx), [own, start], "each its own");

    change(&mut cx, |s| s.tone_mapping = set);
    assert_eq!(tones(&both, &cx), [set, set]);
}
