//! A tooltip, on a button in a window of its own.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Context, Modifiers, Pixels, Point, TestAppContext, VisualTestContext, Window, div, point, px,
};

use crate::components::Button;
use crate::fade::Fades;
use crate::testing::{
    QUICKLY, SLOWLY, fade_over, find, finish_quick_fades, opacity_at, set_up, shows,
};
use crate::theme::{Look, PanelLook};

struct Tipped;

impl Render for Tipped {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                Button::icon("loop", "loop")
                    .tooltip("Loop")
                    .on_click(|_, _, _| {}),
            )
    }
}

/// The app as it starts, its panels Glass, with a window of just the
/// button.
fn open(cx: &mut TestAppContext) -> &mut VisualTestContext {
    cx.update(set_up);
    cx.update(|cx| {
        let look = Look::get(cx);
        Look {
            panels: PanelLook::Glass,
            ..look
        }
        .set(cx);
    });
    let (_, cx) = cx.add_window_view(|_, _| Tipped);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx
}

fn move_to(cx: &mut VisualTestContext, to: Point<Pixels>) {
    cx.simulate_mouse_move(to, None, Modifiers::none());
    cx.run_until_parked();
}

/// The mouse resting on the button till its tooltip shows.
fn rest_on(cx: &mut VisualTestContext, at: Point<Pixels>) {
    move_to(cx, at);
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
}

/// How far in the tooltip is: none where it isn't drawn.
fn tooltip_in(cx: &mut VisualTestContext) -> f32 {
    if !shows(cx, "tooltip") {
        return 0.;
    }
    let tooltip = find(cx, "tooltip").center();
    opacity_at(cx, tooltip)
}

fn partway(opacity: f32) -> bool {
    opacity > 0. && opacity < 0.1
}

#[gpui::test]
fn a_tooltip_fades_in_as_it_shows_and_out_where_it_was_once_it_goes(cx: &mut TestAppContext) {
    let cx = open(cx);
    let button = find(cx, "loop");
    let away = button.center() - point(px(0.), button.size.height * 3.);

    fade_over(cx, SLOWLY);
    rest_on(cx, button.center());
    let coming = tooltip_in(cx);
    assert!(partway(coming), "{coming}: on its way in");
    assert!(
        cx.update(|window, cx| window.run_next_frame(cx)),
        "asking for the next frame meanwhile"
    );
    move_to(cx, away);
    let going = tooltip_in(cx);
    assert!(
        partway(going) && going <= coming + 0.01,
        "{going}: on its way out from about where it got, {coming}"
    );

    // Quickly in, slowly out: each at its own pace.
    let fades = Fades {
        fade_in: QUICKLY,
        fade_out: SLOWLY,
    };
    cx.update(|_, cx| fades.set(cx));
    rest_on(cx, button.center() + point(px(2.), px(0.)));
    finish_quick_fades(cx);
    assert_eq!(tooltip_in(cx), 1., "all the way in");
    let shown = find(cx, "tooltip");
    move_to(cx, away);
    // Past the time it took in.
    finish_quick_fades(cx);
    assert_eq!(find(cx, "tooltip"), shown, "where it was");
    let going = tooltip_in(cx);
    assert!(partway(1. - going), "{going}: on its way out, slower");
    assert!(cx.update(|window, cx| window.run_next_frame(cx)));

    // Shown again as it fades out, it fades in anew.
    fade_over(cx, SLOWLY);
    rest_on(cx, button.center());
    let anew = tooltip_in(cx);
    assert!(partway(anew), "{anew}: in anew");
    fade_over(cx, QUICKLY);
    move_to(cx, away);
    finish_quick_fades(cx);
    assert!(!shows(cx, "tooltip"), "gone once out");

    // With no time to take, at once.
    fade_over(cx, Duration::ZERO);
    rest_on(cx, button.center() + point(px(2.), px(0.)));
    assert_eq!(tooltip_in(cx), 1.);
    move_to(cx, away);
    assert!(!shows(cx, "tooltip"));
}
