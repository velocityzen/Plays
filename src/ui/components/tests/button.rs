//! A button's tooltip, on buttons in a window of their own, and buttons
//! by keyboard, in a window Tab goes through.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    Background, Bounds, Context, Modifiers, MouseButton, Pixels, Point, TestAppContext,
    VisualTestContext, Window, div, point, px,
};

use super::Button;
use crate::app;
use crate::testing::{find, open_tabbed, painted, press, ringed, shows};
use crate::ui::components::Tooltip;
use crate::ui::theme::Theme;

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

/// Whether the window, as it last drew itself, lit `button` up, as the
/// mouse over it does. Not drawn again for the test: what's lit changes
/// only as the window draws it again.
fn lit(cx: &mut VisualTestContext, button: Bounds<Pixels>) -> bool {
    cx.update(|window, cx| {
        let hover = Background::from(Theme::get(window, cx).surface_hover);
        window
            .painted_quads()
            .iter()
            .any(|&(at, background)| background == hover && button.contains(&at.center()))
    })
}

fn is_moving(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| window.is_moving())
}

/// With the left button held down at `at`, the window following the
/// mouse, as from a title bar; the mouse then seeming to go to `to`.
fn drag_window(cx: &mut VisualTestContext, at: Point<Pixels>, to: Point<Pixels>) {
    move_to(cx, at);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.update(|window, _| window.start_window_move());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

#[gpui::test]
fn while_its_window_is_dragged_the_mouse_over_it_neither_lights_it_nor_shows_its_tooltip(
    cx: &mut TestAppContext,
) {
    let cx = open(cx);
    let button = find(cx, "loop");
    let off = button.center() - point(px(0.), button.size.height * 3.);

    // A press dragged over it, the window staying put, lights it.
    move_to(cx, off);
    cx.simulate_mouse_down(off, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(button.center(), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(lit(cx, button), "a drag that moves no window");
    cx.simulate_mouse_up(button.center(), MouseButton::Left, Modifiers::none());
    move_to(cx, off);
    assert!(!lit(cx, button));

    drag_window(cx, off, button.center());
    assert!(is_moving(cx));
    assert!(!lit(cx, button), "not while the window moves");
    wait(cx, 1100);
    assert!(!shows(cx, "tooltip"));

    cx.simulate_mouse_up(button.center(), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(!is_moving(cx));
    assert!(lit(cx, button), "once the button is up");
    move_to(cx, button.center() + point(px(2.), px(0.)));
    wait(cx, 1100);
    assert_eq!(tooltip_lines(cx), ["Loop", "⇧⌘L"], "once the mouse rests");
}

#[gpui::test]
fn a_window_drag_ends_as_the_mouse_moves_with_its_button_up_or_is_pressed(cx: &mut TestAppContext) {
    let cx = open(cx);
    let button = find(cx, "loop");
    let off = button.center() - point(px(0.), button.size.height * 3.);
    drag_window(cx, off, button.center());
    assert!(!lit(cx, button));

    // Its release went to the system; the button is up as the mouse goes on.
    move_to(cx, button.center() + point(px(2.), px(0.)));
    assert!(!is_moving(cx));
    assert!(lit(cx, button));

    // A press ends it too.
    drag_window(cx, off, button.center());
    cx.simulate_mouse_down(button.center(), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(!is_moving(cx));
    cx.simulate_mouse_up(button.center(), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(lit(cx, button));
}

/// A button that counts its clicks.
struct Counted(Rc<Cell<usize>>);

impl Render for Counted {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let clicks = self.0.clone();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                Button::icon("counted", "loop")
                    .on_click(move |_, _, _| clicks.set(clicks.get() + 1)),
            )
    }
}

/// Whether the window, as it last drew itself, showed `button` pressed in.
fn pressed_in(cx: &mut VisualTestContext, button: Bounds<Pixels>) -> bool {
    cx.update(|window, cx| {
        let active = Background::from(Theme::get(window, cx).surface_active);
        window
            .painted_quads()
            .iter()
            .any(|&(at, background)| background == active && button.contains(&at.center()))
    })
}

#[gpui::test]
fn a_press_on_it_that_moves_its_window_is_no_click(cx: &mut TestAppContext) {
    cx.update(app::set_up_for_tests);
    let clicks = Rc::new(Cell::new(0));
    let (_, cx) = cx.add_window_view({
        let clicks = clicks.clone();
        |_, _| Counted(clicks)
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let button = find(cx, "counted");
    let at = button.center();
    let press = |cx: &mut VisualTestContext| {
        move_to(cx, at);
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        assert!(pressed_in(cx, button), "pressed in as it's pressed");
    };
    // As something under it would, once the mouse goes further than a click.
    let moves_window = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.start_window_move());
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
        cx.run_until_parked();
        assert!(!pressed_in(cx, button), "not while the window moves");
        assert!(!lit(cx, button));
    };

    // The window follows the mouse, which is let go over the button.
    press(cx);
    moves_window(cx);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(clicks.get(), 0, "let go over it");
    assert!(
        lit(cx, button) && !pressed_in(cx, button),
        "and lit, not pressed in"
    );

    // The system kept the release, and the mouse moves on over it.
    press(cx);
    moves_window(cx);
    move_to(cx, at + point(px(2.), px(0.)));
    assert_eq!(clicks.get(), 0);
    assert!(lit(cx, button) && !pressed_in(cx, button), "let go there");

    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(clicks.get(), 1, "the next press is a click");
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
