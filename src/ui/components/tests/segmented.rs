//! A row of choices, by keyboard, in a window Tab goes through.

use gpui::prelude::*;
use gpui::{Context, TestAppContext, VisualTestContext, Window, div};

use super::Segmented;
use crate::testing::{open_tabbed, press, ringed};
use crate::ui::components::Button;

/// Three sizes, the one picked kept, a row that's disabled, and a button.
struct Choices {
    picked: usize,
}

impl Render for Choices {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let sizes = [(0, "Small"), (1, "Medium"), (2, "Large")];
        div()
            .flex()
            .flex_col()
            .items_start()
            .gap_2()
            .p_4()
            .child(
                Segmented::new("sizes", &sizes, self.picked).on_select(cx.listener(
                    |this, &picked, _, cx| {
                        this.picked = picked;
                        cx.notify();
                    },
                )),
            )
            .child(
                Segmented::new("dimmed", &[(0, "On"), (1, "Off")], 0)
                    .disabled(true)
                    .on_select(|_, _, _| {}),
            )
            .child(Button::new("after", "After").on_click(|_, _, _| {}))
    }
}

fn open(cx: &mut TestAppContext) -> (gpui::Entity<Choices>, &mut VisualTestContext) {
    open_tabbed(cx, |_, _| Choices { picked: 1 })
}

#[gpui::test]
fn arrows_pick_the_choice_before_or_after_the_one_picked(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let picked = |cx: &mut VisualTestContext| view.read_with(cx, |choices, _| choices.picked);

    press(cx, "tab");
    assert_eq!(
        ringed(cx, &["sizes"]),
        Some("sizes"),
        "a tab stop as a whole"
    );
    press(cx, "right");
    assert_eq!(picked(cx), 2);
    press(cx, "right");
    assert_eq!(picked(cx), 2, "the last stays");
    press(cx, "left up");
    assert_eq!(picked(cx), 0);
    press(cx, "left");
    assert_eq!(picked(cx), 0, "the first stays");
    press(cx, "down");
    assert_eq!(picked(cx), 1);
    press(cx, "alt-right");
    assert_eq!(picked(cx), 1, "not with a modifier");
}

#[gpui::test]
fn a_disabled_row_is_no_tab_stop(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    press(cx, "tab tab");
    assert_eq!(ringed(cx, &["sizes", "dimmed", "after"]), Some("after"));
}
