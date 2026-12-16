use std::time::Duration;

use gpui::{
    Modifiers, MouseButton, MouseDownEvent, MouseExitEvent, MouseUpEvent, Pixels, Point,
    TestAppContext, VisualTestContext, point, px, size,
};

use super::open;
use crate::api::{self, Invocation};
use crate::settings::{PanelLook, Save, Settings};
use crate::testing::{self, find};
use crate::ui::double_click;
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

/// A press and its release at `at`, the `count`th click in a row as the
/// system counts them.
fn click(cx: &mut VisualTestContext, at: Point<Pixels>, count: usize) {
    cx.simulate_event(MouseDownEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: count,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: count,
    });
    cx.run_until_parked();
}

/// A window with clip.mp4 open, paused, its panels Glass, the mouse in
/// the middle of its block; and whether the pointer hides over it.
fn mouse_on_a_block(
    cx: &mut TestAppContext,
) -> (
    VisualTestContext,
    Point<Pixels>,
    impl Fn(&mut VisualTestContext) -> bool,
) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], false);
    cx.update(|_, cx| Settings::update(cx, Save::Later, |s| s.panels = PanelLook::Glass));
    let view = (window.view())
        .read_with(&cx, |view, _| view.views()[0].clone())
        .unwrap();
    let middle = find(&mut cx, "block-0").center();
    cx.simulate_mouse_move(middle, None, Modifiers::none());
    cx.run_until_parked();
    let pointer_hidden =
        move |cx: &mut VisualTestContext| view.read_with(cx, |view, cx| view.pointer_hidden(cx));
    (cx, middle, pointer_hidden)
}

fn wait(cx: &mut VisualTestContext, time: Duration) {
    cx.executor().advance_clock(time);
    cx.run_until_parked();
}

#[gpui::test]
fn a_double_click_on_the_picture_goes_full_screen_and_back_with_the_pointer_showing(
    cx: &mut TestAppContext,
) {
    let (mut cx, middle, pointer_hidden) = mouse_on_a_block(cx);
    let full_screen = |cx: &mut VisualTestContext| cx.update(|window, _| window.is_fullscreen());
    for (way, goes_full_screen) in [("in", true), ("out", false)] {
        assert!(!pointer_hidden(&mut cx), "{way}: the pointer shows");
        click(&mut cx, middle, 1);
        assert!(
            !pointer_hidden(&mut cx),
            "{way}: shown after the first click"
        );
        assert_eq!(controls_shown(&mut cx), 1., "{way}: and so are the bars");
        click(&mut cx, middle, 2);
        assert_eq!(full_screen(&mut cx), goes_full_screen, "{way}: the second");
        wait(&mut cx, double_click::interval() * 2);
        assert!(
            !pointer_hidden(&mut cx),
            "{way}: shown past the double-click time"
        );
        assert_eq!(controls_shown(&mut cx), 1., "{way}: with the bars");
    }

    wait(&mut cx, MOUSE_IDLE * 2);
    assert!(pointer_hidden(&mut cx), "hidden once the mouse rests");
    assert_eq!(controls_shown(&mut cx), 0., "with the bars");
}

#[gpui::test]
fn a_click_on_the_picture_hides_the_pointer_once_no_second_click_follows(cx: &mut TestAppContext) {
    let (mut cx, middle, pointer_hidden) = mouse_on_a_block(cx);
    let soon = double_click::interval() - Duration::from_millis(1);
    click(&mut cx, middle, 1);
    wait(&mut cx, soon);
    assert!(!pointer_hidden(&mut cx), "shown in the double-click time");
    assert_eq!(controls_shown(&mut cx), 1., "and so are the bars");
    wait(&mut cx, Duration::from_millis(1));
    assert!(pointer_hidden(&mut cx), "hidden once it passes");
    assert_eq!(controls_shown(&mut cx), 0., "with the bars");

    // Moved before the double-click time passes, the mouse isn't resting.
    let moved = middle + point(px(5.), px(5.));
    cx.simulate_mouse_move(moved, None, Modifiers::none());
    cx.run_until_parked();
    assert!(!pointer_hidden(&mut cx), "shown as the mouse moves");
    click(&mut cx, moved, 1);
    cx.simulate_mouse_move(middle, None, Modifiers::none());
    wait(&mut cx, double_click::interval() * 2);
    assert!(
        !pointer_hidden(&mut cx),
        "moved after the click, still shown"
    );
    assert_eq!(controls_shown(&mut cx), 1., "with the bars");
}
