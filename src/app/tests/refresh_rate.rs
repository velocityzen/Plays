//! The screens follow the videos in full screen on them.

use gpui::{TestAppContext, VisualTestContext, px, size};
use serde_json::json;

use crate::api::{self, Invocation};
use crate::player_window::{PlayerWindowHandle, all};
use crate::screens;
use crate::screens::refresh_rate::hooks::{self, Fake};
use crate::settings::{Save, Settings};
use crate::testing::{self, fixture};

/// A TV's rates, its own first.
const RATES: [f64; 4] = [60.0, 50.0, 30.0, 24.0];

/// A window with `files`, each known, whose screen has `RATES`, with the
/// setting on; and that screen's name.
fn opened(
    cx: &mut TestAppContext,
    files: &[&str],
) -> (PlayerWindowHandle, VisualTestContext, Fake, String) {
    let (window, mut cx) = testing::start(cx);
    let (fake, screen) = cx.update(|window, cx| {
        let fake = hooks::screens(cx);
        let screen = screens::of(window, cx).unwrap().to_string();
        fake.connect_at(&screen, &RATES);
        Settings::update(cx, Save::Later, |s| s.match_refresh_rate = true);
        (fake, screen)
    });
    open(window, files, &mut cx);
    (window, cx, fake, screen)
}

fn open(window: PlayerWindowHandle, files: &[&str], cx: &mut VisualTestContext) {
    let files = files.iter().map(|file| fixture(file)).collect();
    window
        .update(cx, |player_window, _, cx| {
            player_window.open_paths(files, cx)
        })
        .unwrap();
    known(cx);
}

/// Wait until each file open is known, and what follows from it is done.
fn known(cx: &mut VisualTestContext) {
    testing::wait_until(cx, |cx| {
        cx.read(|cx| (all::blocks(cx).iter()).all(|block| block.read(cx).player().is_known()))
    });
    testing::wait_until_caught_up(cx, testing::STEP);
}

fn run(cx: &mut VisualTestContext, command: &str) {
    TestAppContext::update(cx, |cx| api::run(Invocation::new(command.to_owned()), cx)).unwrap();
    cx.run_until_parked();
}

fn turn(on: bool, cx: &mut VisualTestContext) {
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.match_refresh_rate = on));
    cx.run_until_parked();
}

#[gpui::test]
fn the_screen_matches_the_video_while_it_is_in_full_screen(cx: &mut TestAppContext) {
    let (_, mut cx, fake, screen) = opened(cx, &["clip.mp4"]);
    assert_eq!(fake.tries(), 0, "in a window");
    run(&mut cx, "window.full_screen.toggle");
    assert_eq!(fake.rate(&screen), 50.0);
    run(&mut cx, "window.full_screen.toggle");
    assert_eq!(fake.rate(&screen), 60.0);
    assert_eq!(fake.sets(), 2);
}

#[gpui::test]
fn the_screen_follows_the_setting(cx: &mut TestAppContext) {
    let (_, mut cx, fake, screen) = opened(cx, &["clip.mp4"]);
    turn(false, &mut cx);
    run(&mut cx, "window.full_screen.toggle");
    assert_eq!(fake.tries(), 0, "off");
    turn(true, &mut cx);
    assert_eq!(fake.rate(&screen), 50.0);
    turn(false, &mut cx);
    assert_eq!(fake.rate(&screen), 60.0);
}

/// A window closed in full screen, whether Plays goes on or not.
#[gpui::test]
fn the_screen_goes_back_as_the_window_closes(cx: &mut TestAppContext) {
    let (window, mut cx, fake, screen) = opened(cx, &["clip.mp4"]);
    run(&mut cx, "window.full_screen.toggle");
    assert_eq!(fake.rate(&screen), 50.0);
    let mut app = cx.cx.clone();
    window
        .update(&mut cx, |_, window, _| window.remove_window())
        .unwrap();
    app.run_until_parked();
    assert_eq!(fake.rate(&screen), 60.0);
}

/// The file closes and the window stays in full screen, empty.
#[gpui::test]
fn the_screen_goes_back_as_the_video_closes(cx: &mut TestAppContext) {
    let (window, mut cx, fake, screen) = opened(cx, &["clip.mp4", "tone.m4a"]);
    run(&mut cx, "window.full_screen.toggle");
    assert_eq!(fake.rate(&screen), 50.0, "the only video");
    window
        .update(&mut cx, |player, _, cx| {
            let video = player.all_blocks()[0].entity_id();
            player.close(video, cx);
        })
        .unwrap();
    cx.run_until_parked();
    assert_eq!(fake.rate(&screen), 60.0);
}

#[gpui::test]
fn several_videos_that_play_leave_the_screen_its_own_rate(cx: &mut TestAppContext) {
    let (_, mut cx, fake, screen) = opened(cx, &["clip.mp4", "clip-dv-ipt.mp4"]);
    run(&mut cx, "app.playback.play");
    run(&mut cx, "window.full_screen.toggle");
    assert_eq!(fake.tries(), 0);
    run(&mut cx, "block.zoom");
    let inspect = Invocation::new("block.inspect");
    let shown = TestAppContext::update(&cx, |cx| api::run(inspect, cx)).unwrap();
    let wanted = if shown["frame_rate"] == json!(25.0) {
        50.0
    } else {
        60.0
    };
    assert_eq!(fake.rate(&screen), wanted, "the maximized one alone");
}

/// The window moves to a projector: the first screen goes back, and the
/// projector matches.
#[gpui::test]
fn the_change_moves_with_the_window(cx: &mut TestAppContext) {
    let (window, mut cx, fake, screen) = opened(cx, &["clip.mp4"]);
    let projector = u32::from(cx.add_display(size(px(1280.), px(720.))));
    fake.connect_at(&projector.to_string(), &[60.0, 25.0]);
    run(&mut cx, "window.full_screen.toggle");
    assert_eq!(fake.rate(&screen), 50.0);
    window
        .update(&mut cx, |player, window, cx| {
            player.show_on_screen(projector, window, cx)
        })
        .unwrap();
    cx.run_until_parked();
    testing::tick(window, &mut cx);
    cx.run_until_parked();
    assert_eq!(fake.rate(&screen), 60.0);
    assert_eq!(fake.rate(&projector.to_string()), 25.0);
}
