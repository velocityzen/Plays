//! What a block draws, in a window of the test's own.

use gpui::{
    Modifiers, MouseExitEvent, Pixels, Point, TestAppContext, VisualTestContext, point, px,
};

use crate::api::{self, Invocation};
use crate::testing::{self, fixture, hover, shows};
use crate::ui::theme::layout::WINDOW_SIZE;
use crate::ui::theme::motion::MOUSE_IDLE;

/// Parts of the header and of the controls.
const BARS: [&str; 4] = ["block-title", "maximize", "seek", "volume"];
const NONE: [&str; 0] = [];

/// Those of `BARS` drawn.
fn drawn(cx: &mut VisualTestContext) -> Vec<&'static str> {
    BARS.into_iter().filter(|bar| shows(cx, bar)).collect()
}

fn move_to(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
}

/// The mouse resting long enough to count as gone.
fn rest(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(MOUSE_IDLE * 2);
    cx.run_until_parked();
}

fn mouse_out(cx: &mut VisualTestContext) {
    cx.simulate_event(MouseExitEvent {
        position: point(px(-4.), px(-4.)),
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_playing_blocks_bars_are_drawn_only_while_they_can_show(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    window
        .update(&mut cx, |player_window, _, cx| {
            player_window.open_paths(vec![fixture("clip.mp4")], cx)
        })
        .unwrap();
    let started = testing::wait_until(&mut cx, |cx| testing::all_started(window, 1, cx));
    assert!(started, "it plays");
    let middle = point(WINDOW_SIZE.width / 2., WINDOW_SIZE.height / 2.);

    move_to(&mut cx, middle);
    assert_eq!(drawn(&mut cx), BARS, "the mouse over it");
    rest(&mut cx);
    assert_eq!(drawn(&mut cx), NONE, "the mouse resting");
    move_to(&mut cx, middle + point(px(5.), px(5.)));
    assert_eq!(drawn(&mut cx), BARS, "moved");

    hover(&mut cx, "seek");
    rest(&mut cx);
    assert_eq!(drawn(&mut cx), BARS, "resting on them");
    mouse_out(&mut cx);
    assert_eq!(drawn(&mut cx), NONE, "the mouse gone");
    // Back, it's off them, as they go once it rests.
    move_to(&mut cx, middle);
    assert_eq!(drawn(&mut cx), BARS);
    rest(&mut cx);
    assert_eq!(drawn(&mut cx), NONE, "resting off them");

    // Paused, they're drawn wherever the mouse is.
    let block = window
        .read_with(&cx, |player_window, _| player_window.players()[0].clone())
        .unwrap();
    let name = block.read_with(&cx, |block, _| block.id().to_string());
    TestAppContext::update(&cx, |cx| {
        api::run(Invocation::new("block.playback.pause").on_block(name), cx)
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(drawn(&mut cx), BARS, "paused");
    mouse_out(&mut cx);
    assert_eq!(drawn(&mut cx), BARS, "paused, the mouse gone");
}
