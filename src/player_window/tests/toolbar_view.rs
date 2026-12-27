use gpui::{Decorations, Modifiers, TestAppContext, Tiling, VisualTestContext, point, px};

use super::shows_over_video;
use crate::testing::{self, click, find, fixture, painted, shows};
use ui::theme::layout::{TOOLBAR_HEIGHT, TOOLBAR_REVEAL};

const BUTTONS: [&str; 3] = ["minimize-window", "zoom-window", "close-window"];

#[gpui::test]
fn where_the_app_draws_the_decorations_the_toolbar_is_the_title_bar(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    click(&mut cx, "drag-area");
    assert_eq!(cx.moves(), 0, "the system's title bar moves it");
    for button in BUTTONS {
        assert!(!shows(&mut cx, button), "{button}");
    }

    cx.simulate_decorations(Decorations::Client {
        tiling: Tiling::default(),
    });
    cx.run_until_parked();
    click(&mut cx, "drag-area");
    assert_eq!(cx.moves(), 1);
    // Past Settings, at the toolbar's end.
    let mut left = find(&mut cx, "settings").right();
    for button in BUTTONS {
        let at = find(&mut cx, button);
        assert!(at.left() >= left, "{button} after what's before it");
        left = at.right();
    }
    click(&mut cx, "minimize-window");
    assert!(cx.is_minimized());
    click(&mut cx, "zoom-window");
    assert!(cx.update(|window, _| window.is_maximized()));
    assert_eq!(cx.moves(), 1, "the buttons don't move it");

    click(&mut cx, "close-window");
    assert!(
        window.update(&mut cx, |_, _, _| ()).is_err(),
        "the window and its files closed"
    );
}

#[gpui::test]
fn with_nothing_open_it_says_nothing_and_with_a_file_how_many(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    let said = |cx: &mut _| {
        let area = find(cx, "drag-area");
        painted(cx)
            .into_iter()
            .filter(|(_, at)| area.contains(&at.center()))
            .map(|(text, _)| text.to_string())
            .collect::<Vec<_>>()
    };
    assert_eq!(said(&mut cx), Vec::<String>::new(), "nothing");

    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    testing::wait_until(&mut cx, |cx| {
        window
            .read_with(cx, |player_window, _| player_window.all_blocks().len() == 1)
            .unwrap()
    });
    assert_eq!(said(&mut cx), ["1 file"]);
}

#[test]
fn in_full_screen_it_shows_from_the_top_edge_till_the_mouse_leaves_it() {
    let below = |y| y + px(0.5);
    assert!(shows_over_video(false, px(0.)), "at the edge");
    assert!(shows_over_video(false, TOOLBAR_REVEAL));
    assert!(!shows_over_video(false, below(TOOLBAR_REVEAL)), "not yet");
    assert!(!shows_over_video(false, px(20.)), "not from below");
    assert!(shows_over_video(true, px(20.)), "over it");
    assert!(shows_over_video(true, TOOLBAR_HEIGHT - px(0.5)));
    assert!(!shows_over_video(true, TOOLBAR_HEIGHT), "off it");
}

/// Move the mouse to `y` from the window's top, halfway across.
fn mouse_at(cx: &mut VisualTestContext, y: f32) {
    let width = cx.update(|window, _| window.viewport_size().width);
    cx.simulate_mouse_move(point(width / 2., px(y)), None, Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn in_full_screen_it_shows_over_the_video_while_the_mouse_is_at_the_top(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    cx.simulate_decorations(Decorations::Client {
        tiling: Tiling::tiled(),
    });
    cx.update(|window, _| window.toggle_fullscreen());
    cx.run_until_parked();
    mouse_at(&mut cx, 300.);
    assert!(!shows(&mut cx, "open-url"), "not in full screen");
    for button in BUTTONS {
        assert!(!shows(&mut cx, button), "nor {button}");
    }

    mouse_at(&mut cx, 0.);
    let toolbar = find(&mut cx, "toolbar-over-video");
    assert_eq!(toolbar.top(), px(0.), "over the video, at the top");
    assert!(shows(&mut cx, "open-url"));
    let buttons = ["minimize-window", "leave-full-screen", "close-window"];
    for button in buttons {
        assert!(
            toolbar.contains(&find(&mut cx, button).center()),
            "{button} with it"
        );
    }
    assert!(
        !shows(&mut cx, "zoom-window"),
        "leaving full screen in its place"
    );
    mouse_at(&mut cx, 30.);
    assert!(shows(&mut cx, "open-url"), "while the mouse is over it");
    mouse_at(&mut cx, 60.);
    assert!(!shows(&mut cx, "open-url"), "gone as it leaves");

    mouse_at(&mut cx, 0.);
    click(&mut cx, "leave-full-screen");
    cx.run_until_parked();
    assert!(!cx.update(|window, _| window.is_fullscreen()));
    mouse_at(&mut cx, 300.);
    assert!(shows(&mut cx, "open-url"), "over the blocks again");
    assert!(shows(&mut cx, "zoom-window"));
}

#[gpui::test]
fn showing_video_only_there_is_no_toolbar_nor_one_over_the_video_in_full_screen(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    let video_only = |on, cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, window, cx| {
                player_window.set_video_only(on, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
    };
    let at_the_top = |cx: &mut VisualTestContext| {
        cx.simulate_mouse_move(point(px(200.), px(0.)), None, Modifiers::none());
        cx.run_until_parked();
        shows(cx, "toolbar-over-video")
    };
    assert!(shows(&mut cx, "drag-area"));
    video_only(true, &mut cx);
    assert!(!shows(&mut cx, "drag-area"));
    cx.update(|window, _| window.toggle_fullscreen());
    assert!(!at_the_top(&mut cx), "nor in full screen");
    video_only(false, &mut cx);
    assert!(at_the_top(&mut cx), "back");
}

/// The toolbar ends in Settings' button. macOS has a menu bar instead,
/// and draws the window's buttons itself.
#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn the_toolbar_leaves_the_windows_buttons_where_every_windows_are(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    testing::assert_buttons_in_place(&mut cx, "settings", "minimize-window");
}
