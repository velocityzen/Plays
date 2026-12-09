use gpui::{Modifiers, MouseExitEvent, TestAppContext, VisualTestContext, point, px, size};

use super::open;
use crate::api::{self, Invocation};
use crate::settings::{PanelLook, Save, Settings};
use crate::testing::{self, find};
use crate::ui::theme::motion::MOUSE_IDLE;

/// How much the controls show: the opacity of the panel under the seek
/// bar, none where it isn't drawn.
fn controls_shown(cx: &mut VisualTestContext) -> f32 {
    if !testing::shows(cx, "seek") {
        return 0.;
    }
    let seek = find(cx, "seek").center();
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    cx.update(|window, _| window.painted_backdrops())
        .into_iter()
        .find(|(bounds, _)| bounds.contains(&seek))
        .map_or(0., |(_, style)| style.opacity)
}

/// The mouse gone out of the window, as it goes to grab an edge.
fn mouse_out(cx: &mut VisualTestContext) {
    cx.simulate_event(MouseExitEvent {
        position: point(px(-4.), px(-4.)),
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    cx.run_until_parked();
}

// The toolbar is Linux's.
#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn in_full_screen_the_toolbar_goes_as_the_mouse_leaves_the_window(cx: &mut TestAppContext) {
    let (_, mut cx) = testing::start(cx);
    cx.update(|window, _| window.toggle_fullscreen());
    cx.simulate_mouse_move(point(px(200.), px(0.)), None, Modifiers::none());
    cx.run_until_parked();
    assert!(
        testing::shows(&mut cx, "toolbar-over-video"),
        "the mouse at the top"
    );
    mouse_out(&mut cx);
    assert!(
        !testing::shows(&mut cx, "toolbar-over-video"),
        "gone with it"
    );
}

#[gpui::test]
fn a_window_resized_shows_its_controls_until_it_rests(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.panels = PanelLook::Glass));
    mouse_out(&mut cx);
    assert_eq!(controls_shown(&mut cx), 0., "playing, the mouse gone");

    for (width, height) in [(700., 500.), (420., 320.), (900., 600.)] {
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked();
        assert_eq!(
            controls_shown(&mut cx),
            1.,
            "{width}×{height}: shown as it's resized"
        );
    }
    cx.executor().advance_clock(MOUSE_IDLE / 2);
    cx.run_until_parked();
    assert_eq!(controls_shown(&mut cx), 1., "still, not long after");
    cx.executor().advance_clock(MOUSE_IDLE);
    cx.run_until_parked();
    assert_eq!(controls_shown(&mut cx), 0., "gone once it rests");

    cx.simulate_resize(size(px(900.), px(600.)));
    cx.run_until_parked();
    assert_eq!(controls_shown(&mut cx), 0., "nor at the size it was");
}

#[gpui::test]
fn showing_video_only_the_traffic_lights_stay_gone_as_the_mouse_moves(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    let shown_as_moved = |cx: &mut VisualTestContext, x: f32| {
        cx.simulate_mouse_move(point(px(x), px(100.)), None, Modifiers::none());
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        window
            .view()
            .read_with(cx, |view, _| view.traffic_lights_shown)
            .unwrap()
    };
    let video_only = |on, cx: &mut VisualTestContext| {
        window
            .update(cx, |player_window, window, cx| {
                player_window.set_video_only(on, window, cx)
            })
            .unwrap();
        cx.run_until_parked();
    };
    assert!(shown_as_moved(&mut cx, 200.), "paused, the mouse in");
    video_only(true, &mut cx);
    assert!(!shown_as_moved(&mut cx, 220.));
    assert!(!shown_as_moved(&mut cx, 240.), "nor as it moves again");
    video_only(false, &mut cx);
    assert!(shown_as_moved(&mut cx, 260.), "back");
}

#[gpui::test]
fn the_traffic_lights_follow_the_mouse_playing_or_paused_but_stay_in_an_empty_window(
    cx: &mut TestAppContext,
) {
    let (window, mut cx) = testing::start(cx);
    let shown = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        (window.view())
            .read_with(cx, |view, _| view.traffic_lights_shown)
            .unwrap()
    };
    let move_to = |cx: &mut VisualTestContext, x: f32| {
        cx.simulate_mouse_move(point(px(x), px(100.)), None, Modifiers::none());
        cx.run_until_parked();
    };
    mouse_out(&mut cx);
    assert!(shown(&mut cx), "empty, the mouse gone");

    open(window, &mut cx, &["clip.mp4"], true);
    for state in ["playing", "paused"] {
        move_to(&mut cx, 200.);
        assert!(shown(&mut cx), "{state}, the mouse in");
        mouse_out(&mut cx);
        assert!(!shown(&mut cx), "{state}, the mouse gone");
        move_to(&mut cx, 220.);
        assert!(shown(&mut cx), "{state}, back");
        cx.executor().advance_clock(MOUSE_IDLE * 2);
        cx.run_until_parked();
        assert!(!shown(&mut cx), "{state}, the mouse resting");

        let block =
            (window.read_with(&cx, |player_window, _| player_window.blocks()[0].clone())).unwrap();
        let name = block.read_with(&cx, |block, _| block.id().to_string());
        TestAppContext::update(&cx, |cx| {
            api::run(Invocation::new("block.playback.pause").on_block(name), cx)
        })
        .unwrap();
        cx.run_until_parked();
    }
}
