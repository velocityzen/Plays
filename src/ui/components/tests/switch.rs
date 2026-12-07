//! A switch, by keyboard, in a window Tab goes through.

use gpui::prelude::*;
use gpui::{Context, TestAppContext, Window, div};

use super::Switch;
use crate::testing::{open_tabbed, press, ringed};

/// A switch that flips, one disabled, one that does nothing, and another.
struct Switches {
    on: bool,
}

impl Render for Switches {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .child(
                Switch::new("first", self.on).on_toggle(cx.listener(|this, &on, _, cx| {
                    this.on = on;
                    cx.notify();
                })),
            )
            .child(
                Switch::new("dimmed", true)
                    .disabled(true)
                    .on_toggle(|_, _, _| {}),
            )
            .child(Switch::new("idle", false))
            .child(Switch::new("last", false).on_toggle(|_, _, _| {}))
    }
}

const SWITCHES: &[&str] = &["first", "dimmed", "idle", "last"];

#[gpui::test]
fn tab_goes_past_a_switch_that_does_nothing_and_space_flips_one(cx: &mut TestAppContext) {
    let (view, cx) = open_tabbed(cx, |_, _| Switches { on: false });
    press(cx, "tab");
    assert_eq!(ringed(cx, SWITCHES), Some("first"), "ringed round");
    press(cx, "space");
    assert!(view.read_with(cx, |switches, _| switches.on));
    press(cx, "tab");
    assert_eq!(
        ringed(cx, SWITCHES),
        Some("last"),
        "neither a disabled switch nor one with nothing to do is a tab stop"
    );
}
