//! A window Tab goes through, as Settings is, and where the keys are in it.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyView, Bounds, Context, Entity, FocusHandle, KeyDownEvent, Pixels, TestAppContext,
    VisualTestContext, Window, div, px,
};

use super::{find, press, shows};
use crate::app;
use crate::ui::focus;

/// Settings' way with the keys, round a view: Tab and ⇧Tab go through its
/// controls, the ring showing till the mouse is pressed.
struct Tabbed {
    focus: FocusHandle,
    view: AnyView,
}

impl Render for Tabbed {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(|event: &KeyDownEvent, window, cx| {
                let key = &event.keystroke;
                if key.key == "tab" && !key.modifiers.secondary() {
                    focus::tab(!key.modifiers.shift, window, cx);
                }
            })
            .capture_any_mouse_down(|_, window, cx| focus::pressed(window, cx))
            .child(self.view.clone())
    }
}

/// The app as it starts, with a window that Tab goes through of the view
/// `build` makes, in front, the keys on it.
pub fn open_tabbed<V: Render>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> (Entity<V>, &mut VisualTestContext) {
    cx.update(app::set_up_for_tests);
    let made = Rc::new(RefCell::new(None));
    let (_, cx) = cx.add_window_view({
        let made = made.clone();
        move |window, cx| {
            focus::navigate(window, cx);
            let view = cx.new(|cx| build(window, cx));
            *made.borrow_mut() = Some(view.clone());
            let focus = cx.focus_handle();
            window.focus(&focus);
            Tabbed {
                focus,
                view: view.into(),
            }
        }
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let view = made.borrow_mut().take().expect("the view made");
    (view, cx)
}

/// What the ring is round, of the elements tagged `selectors` drawn, if
/// one.
pub fn ringed(cx: &mut VisualTestContext, selectors: &[&'static str]) -> Option<&'static str> {
    if !shows(cx, "focus-ring") {
        return None;
    }
    let ring = find(cx, "focus-ring");
    selectors
        .iter()
        .copied()
        .find(|&selector| shows(cx, selector) && around(ring, find(cx, selector)))
}

/// Press Tab till the ring is round the element tagged `selector`, as
/// many times as it takes, up to a hundred.
pub fn tab_to(cx: &mut VisualTestContext, selector: &'static str) {
    for _ in 0..100 {
        press(cx, "tab");
        if ringed(cx, &[selector]).is_some() {
            return;
        }
    }
    panic!("Tab never gets to {selector:?}");
}

/// Whether `ring` is just outside `control`, all round it.
fn around(ring: Bounds<Pixels>, control: Bounds<Pixels>) -> bool {
    let near = |a: Pixels, b: Pixels| (a - b).abs() <= px(4.);
    ring.contains(&control.origin)
        && ring.contains(&control.bottom_right())
        && near(ring.left(), control.left())
        && near(ring.right(), control.right())
        && near(ring.top(), control.top())
        && near(ring.bottom(), control.bottom())
}

/// Which of the menu rows tagged `rows` is lit as the keys' row, if one.
pub fn lit(cx: &mut VisualTestContext, rows: &[&'static str]) -> Option<&'static str> {
    if !shows(cx, "lit") {
        return None;
    }
    let lit = find(cx, "lit").center();
    rows.iter()
        .copied()
        .find(|&row| shows(cx, row) && find(cx, row).contains(&lit))
}
