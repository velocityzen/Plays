//! Going through a window's controls by keyboard, in a window of a few
//! that Tab goes through, one far down a list that scrolls.

use gpui::prelude::*;
use gpui::{
    Context, KeyDownEvent, KeyUpEvent, Keystroke, ScrollHandle, TestAppContext, VisualTestContext,
    Window, div, px,
};

use super::{reveal_from, reveal_in};
use crate::testing::{click, find, open_tabbed, press, ringed, scroll_to_top, shows};
use crate::ui::components::{Button, Switch};

/// A button, a switch, and far below them another button, each counting
/// what reaches it.
struct Controls {
    scroll: ScrollHandle,
    pressed: [usize; 2],
    on: bool,
}

impl Render for Controls {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("list")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .items_start()
            .gap_2()
            .p_4()
            .child(reveal_from())
            .child(
                Button::new("first", "First").on_click(cx.listener(|this, _, _, cx| {
                    this.pressed[0] += 1;
                    cx.notify();
                })),
            )
            .child(
                Switch::new("switch", self.on).on_toggle(cx.listener(|this, &on, _, cx| {
                    this.on = on;
                    cx.notify();
                })),
            )
            .child(div().flex_none().h(px(2000.)))
            .child(
                Button::new("last", "Last").on_click(cx.listener(|this, _, _, cx| {
                    this.pressed[1] += 1;
                    cx.notify();
                })),
            )
            .child(reveal_in(&self.scroll))
    }
}

/// A window of the controls, that Tab goes through, as Settings is.
fn open(cx: &mut TestAppContext) -> (gpui::Entity<Controls>, &mut VisualTestContext) {
    open_tabbed(cx, |_, _| Controls {
        scroll: ScrollHandle::new(),
        pressed: [0; 2],
        on: false,
    })
}

fn in_view(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    let height = cx.update(|window, _| window.viewport_size().height);
    let bounds = find(cx, selector);
    bounds.top() >= px(0.) && bounds.bottom() <= height
}

const CONTROLS: &[&str] = &["first", "switch", "last"];

#[gpui::test]
fn tab_goes_from_control_to_control_ringed_till_the_mouse_is_pressed(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    assert!(!shows(cx, "focus-ring"), "no ring before a key moves");

    press(cx, "tab");
    assert_eq!(ringed(cx, CONTROLS), Some("first"));
    press(cx, "tab");
    assert_eq!(ringed(cx, CONTROLS), Some("switch"));
    press(cx, "shift-tab");
    assert_eq!(ringed(cx, CONTROLS), Some("first"), "⇧Tab goes back");

    click(cx, "switch");
    assert!(view.read_with(cx, |view, _| view.on), "the click flips it");
    assert!(!shows(cx, "focus-ring"), "the mouse takes the ring away");
    press(cx, "tab");
    assert_eq!(
        ringed(cx, CONTROLS),
        Some("last"),
        "from the switch the click focused, and ringed again"
    );
    press(cx, "tab");
    assert_eq!(
        ringed(cx, CONTROLS),
        Some("first"),
        "the first after the last"
    );
}

#[gpui::test]
fn space_and_return_press_the_control_focused(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    press(cx, "tab");
    press(cx, "space");
    press(cx, "enter");
    assert_eq!(view.read_with(cx, |view, _| view.pressed), [2, 0]);

    press(cx, "tab");
    press(cx, "space");
    assert!(
        view.read_with(cx, |view, _| view.on),
        "Space flips the switch"
    );
    press(cx, "enter");
    assert!(!view.read_with(cx, |view, _| view.on), "and Return back");
}

#[gpui::test]
fn a_key_pressed_elsewhere_doesnt_press_the_control_it_is_let_go_on(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let enter = Keystroke::parse("enter").unwrap();
    cx.simulate_event(KeyDownEvent {
        keystroke: enter.clone(),
        is_held: false,
    });
    // The keys go on to the button while Return is down, as they go back to
    // a menu's button once Return picks from it.
    press(cx, "tab");
    cx.simulate_event(KeyUpEvent { keystroke: enter });
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |view, _| view.pressed), [0, 0]);

    press(cx, "enter");
    assert_eq!(
        view.read_with(cx, |view, _| view.pressed),
        [1, 0],
        "pressed there, it is"
    );
}

#[gpui::test]
fn a_control_keys_go_to_scrolls_into_view_once(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    assert!(!in_view(cx, "last"), "the last button starts out of view");

    press(cx, "shift-tab");
    assert_eq!(
        ringed(cx, CONTROLS),
        Some("last"),
        "⇧Tab from none: the last"
    );
    assert!(in_view(cx, "last"), "scrolled into view");

    scroll_to_top(cx);
    assert!(
        !in_view(cx, "last"),
        "scrolled away, it stays away till keys move"
    );

    press(cx, "tab");
    press(cx, "tab");
    assert_eq!(ringed(cx, CONTROLS), Some("switch"));
    assert!(in_view(cx, "switch"));
    press(cx, "tab");
    assert!(in_view(cx, "last"), "and back to the last");
}
