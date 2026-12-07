//! A button's tooltip, on buttons in a window of their own, and buttons
//! by keyboard, in a window Tab goes through.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Context, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext, Window, div,
    point, px,
};

use super::Button;
use crate::app;
use crate::testing::{find, open_tabbed, painted, press, ringed, shows};
use crate::ui::components::Tooltip;

/// A button that says what it does with its keys, a disabled one, and one
/// at the bottom right corner, with no room below or right of it.
struct Buttons;

impl Render for Buttons {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .gap_4()
            .child(
                Button::icon("loop", "loop")
                    .tooltip(Tooltip::new("Loop").keys(Some("⇧⌘L")))
                    .on_click(|_, _, _| {}),
            )
            .child(
                Button::icon("next", "next")
                    .tooltip("Next File")
                    .disabled(true),
            )
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .right_0()
                    .child(Button::icon("cornered", "close").tooltip("Close Block")),
            )
    }
}

/// The app as it starts, with a window of just the buttons, in front.
fn open(cx: &mut TestAppContext) -> &mut VisualTestContext {
    cx.update(app::set_up_for_tests);
    let (_, cx) = cx.add_window_view(|_, _| Buttons);
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx
}

fn move_to(cx: &mut VisualTestContext, to: Point<Pixels>) {
    cx.simulate_mouse_move(to, None, Modifiers::none());
    cx.run_until_parked();
}

/// Let `ms` go by on the clock tooltips wait by.
fn wait(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
}

/// The lines of text drawn in the tooltip.
fn tooltip_lines(cx: &mut VisualTestContext) -> Vec<String> {
    let tooltip = find(cx, "tooltip");
    painted(cx)
        .into_iter()
        .filter(|(_, at)| tooltip.contains(&at.center()))
        .map(|(text, _)| text.to_string())
        .collect()
}

#[gpui::test]
fn its_tooltip_says_what_it_does_under_it_once_the_mouse_rests_on_it(cx: &mut TestAppContext) {
    let cx = open(cx);
    let button = find(cx, "loop");

    // Near its top left corner: where on it doesn't matter.
    move_to(cx, button.origin + point(px(3.), px(3.)));
    wait(cx, 800);
    assert!(!shows(cx, "tooltip"), "not as the mouse goes by");
    wait(cx, 300);
    assert_eq!(tooltip_lines(cx), ["Loop", "⇧⌘L"], "its keys after it");
    let tooltip = find(cx, "tooltip");
    assert!(
        (tooltip.center().x - button.center().x).abs() <= px(1.)
            && (tooltip.top() - button.bottom() - px(8.)).abs() <= px(1.),
        "{tooltip:?} is centered 8 px under {button:?}"
    );
    let text = painted(cx)
        .into_iter()
        .filter(|(_, at)| tooltip.contains(&at.center()))
        .map(|(_, at)| at)
        .reduce(|a, b| a.union(&b))
        .unwrap();
    let curve = tooltip.size.height / 2.;
    assert!(
        text.left() - tooltip.left() >= curve && tooltip.right() - text.right() >= curve,
        "{text:?} keeps clear of the ends of {tooltip:?}"
    );

    cx.simulate_mouse_down(button.center(), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(button.center(), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(!shows(cx, "tooltip"), "a click takes it away");

    move_to(cx, button.center() - point(px(0.), button.size.height * 3.));
    wait(cx, 1100);
    assert!(!shows(cx, "tooltip"), "off it");
}

#[gpui::test]
fn a_click_before_its_tooltip_shows_keeps_it_from_showing(cx: &mut TestAppContext) {
    let cx = open(cx);
    let button = find(cx, "loop");
    move_to(cx, button.center());
    wait(cx, 500);
    cx.simulate_mouse_down(button.center(), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(button.center(), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    wait(cx, 1100);
    assert!(!shows(cx, "tooltip"), "not once it would have");

    move_to(cx, button.center() + point(px(2.), px(0.)));
    wait(cx, 1100);
    assert_eq!(
        tooltip_lines(cx),
        ["Loop", "⇧⌘L"],
        "once the mouse rests again"
    );
}

#[gpui::test]
fn a_disabled_button_says_what_it_would_do(cx: &mut TestAppContext) {
    let cx = open(cx);
    let button = find(cx, "next");
    move_to(cx, button.center());
    wait(cx, 1100);
    assert_eq!(tooltip_lines(cx), ["Next File"], "no keys when given none");
}

#[gpui::test]
fn with_no_room_under_it_its_tooltip_is_over_it_inside_the_window(cx: &mut TestAppContext) {
    let cx = open(cx);
    let button = find(cx, "cornered");
    move_to(cx, button.center());
    wait(cx, 1100);
    assert_eq!(tooltip_lines(cx), ["Close Block"]);
    let tooltip = find(cx, "tooltip");
    let width = cx.update(|window, _| window.viewport_size().width);
    assert!(
        (button.top() - tooltip.bottom() - px(8.)).abs() <= px(1.)
            && (width - tooltip.right() - px(8.)).abs() <= px(1.),
        "{tooltip:?} is 8 px over {button:?} and from the window's side"
    );
}

/// A button, one disabled, one with nothing to do, and another.
struct Row;

impl Render for Row {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .gap_2()
            .p_4()
            .child(Button::new("first", "First").on_click(|_, _, _| {}))
            .child(
                Button::new("dimmed", "Dimmed")
                    .disabled(true)
                    .on_click(|_, _, _| {}),
            )
            .child(Button::new("idle", "Idle"))
            .child(Button::new("last", "Last").on_click(|_, _, _| {}))
    }
}

const ROW: &[&str] = &["first", "dimmed", "idle", "last"];

#[gpui::test]
fn tab_goes_past_a_button_that_does_nothing(cx: &mut TestAppContext) {
    let (_, cx) = open_tabbed(cx, |_, _| Row);
    press(cx, "tab");
    assert_eq!(ringed(cx, ROW), Some("first"), "ringed round");
    press(cx, "tab");
    assert_eq!(
        ringed(cx, ROW),
        Some("last"),
        "neither a disabled button nor one with nothing to do is a tab stop"
    );
    press(cx, "shift-tab");
    assert_eq!(ringed(cx, ROW), Some("first"));
}
