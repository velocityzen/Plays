use gpui::{Modifiers, MouseExitEvent, TestAppContext, VisualTestContext, point, px, size};

use super::open;
use crate::settings::{PanelLook, Settings};
use crate::ui::testing::{self, find};
use crate::ui::theme::motion::MOUSE_IDLE;

/// How much the controls show: the opacity of the panel under the seek
/// bar, none where it isn't drawn.
fn controls_shown(cx: &mut VisualTestContext) -> f32 {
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

#[gpui::test]
fn a_window_resized_shows_its_controls_until_it_rests(cx: &mut TestAppContext) {
    let (window, mut cx) = testing::start(cx);
    open(window, &mut cx, &["clip.mp4"], true);
    cx.update(|_, cx| Settings::update(cx, false, |s| s.panels = PanelLook::Glass));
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
