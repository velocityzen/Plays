//! A fader dragged, and by keyboard, in a window of its own.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    Context, Modifiers, MouseButton, MouseDownEvent, TestAppContext, VisualTestContext, Window,
    div, point, px,
};

use super::{Fader, SliderEvent};
use crate::components::Slide;
use crate::testing::{double_click, drag_by, find, hold_from, open_tabbed, press, ringed, set_up};

/// A fader, how it's dragged, and all that it reported.
#[derive(Default)]
struct Gain {
    value: f32,
    dragging: Rc<Cell<bool>>,
    told: Rc<RefCell<Vec<SliderEvent>>>,
}

impl Render for Gain {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().items_center().child(
            Fader::new("gain", self.value, self.dragging.clone())
                .snap(px(5.))
                .on_change(cx.listener(|this, event: &SliderEvent, _, cx| {
                    this.value = event.value;
                    this.told.borrow_mut().push(*event);
                    cx.notify();
                })),
        )
    }
}

fn knob(cx: &mut VisualTestContext) -> f32 {
    f32::from(find(cx, "gain-knob").center().y)
}

#[gpui::test]
fn it_goes_up_and_down_with_the_mouse_and_lands_on_its_middle(cx: &mut TestAppContext) {
    cx.update(set_up);
    let (gain, cx) = cx.add_window_view(|_, _| Gain::default());
    let bar = find(cx, "gain");
    assert!(bar.size.height > bar.size.width * 4.);
    let value = |cx: &VisualTestContext| gain.read_with(cx, |gain, _| gain.value);
    let lowest = knob(cx);
    assert!(lowest < f32::from(bar.bottom()), "the knob stays inside");

    // The end is above, also far above it, and beside it.
    let from = find(cx, "gain-knob").center();
    let at = hold_from(cx, from, point(px(300.), px(-900.)));
    assert_eq!(value(cx), 1.0);
    assert!(gain.read_with(cx, |gain, _| gain.dragging.get()));
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert!(!gain.read_with(cx, |gain, _| gain.dragging.get()));
    cx.run_until_parked();
    let highest = knob(cx);
    assert!(highest < lowest);
    let told = gain.read_with(cx, |gain, _| gain.told.take());
    let slides: Vec<Slide> = told.iter().map(|event| event.slide).collect();
    assert_eq!(slides[0], Slide::Start);
    assert_eq!(slides[slides.len() - 1], Slide::End);

    // A quarter up from the lowest, and near the middle on it.
    drag_by(cx, "gain-knob", point(px(0.), px(900.)));
    assert_eq!(value(cx), 0.0);
    drag_by(cx, "gain-knob", point(px(0.), px((highest - lowest) / 4.)));
    assert!((value(cx) - 0.25).abs() < 0.01, "{}", value(cx));
    for beside in [-4., 4.] {
        let to_middle = f32::from(bar.center().y) - knob(cx);
        drag_by(cx, "gain-knob", point(px(0.), px(to_middle + beside)));
        assert_eq!(value(cx), 0.5, "{beside}");
    }
    drag_by(cx, "gain-knob", point(px(0.), px(8.)));
    assert!(value(cx) < 0.5, "further away it's where the mouse is");
}

/// A double click puts it back in the middle, wherever on it, and what the
/// mouse does before it's let go moves it no more.
#[gpui::test]
fn a_double_click_puts_it_back_in_the_middle(cx: &mut TestAppContext) {
    cx.update(set_up);
    let (gain, cx) = cx.add_window_view(|_, _| Gain::default());
    let value = |cx: &VisualTestContext| gain.read_with(cx, |gain, _| gain.value);
    drag_by(cx, "gain-knob", point(px(0.), px(-900.)));
    for at in ["gain-knob", "gain"] {
        drag_by(cx, "gain-knob", point(px(0.), px(30.)));
        assert_ne!(value(cx), 0.5);
        gain.read_with(cx, |gain, _| gain.told.take());
        double_click(cx, at);
        assert_eq!(value(cx), 0.5, "{at}");
        let told = gain.read_with(cx, |gain, _| gain.told.take());
        let last = told.last().unwrap();
        assert_eq!((last.value, last.slide), (0.5, Slide::End), "{told:?}");
        let ends = told.iter().filter(|event| event.slide == Slide::End);
        assert_eq!(ends.count(), 2, "the first click's, and the second's");
    }

    let at = find(cx, "gain-knob").center();
    cx.simulate_event(MouseDownEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    assert!(!gain.read_with(cx, |gain, _| gain.dragging.get()));
    let away = at + point(px(0.), px(-40.));
    cx.simulate_mouse_move(away, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(away, MouseButton::Left, Modifiers::none());
    assert_eq!(value(cx), 0.5);
}

#[gpui::test]
fn arrows_move_it_a_step_and_stop_at_its_ends(cx: &mut TestAppContext) {
    let (gain, cx) = open_tabbed(cx, |_, _| Gain::default());
    let value = |cx: &VisualTestContext| gain.read_with(cx, |gain, _| gain.value);
    press(cx, "up");
    assert_eq!(value(cx), 0.0, "without the keys");
    press(cx, "tab");
    assert_eq!(
        ringed(cx, &["gain", "gain-knob"]),
        Some("gain-knob"),
        "the ring round its knob"
    );
    press(cx, "down");
    assert_eq!(value(cx), 0.0, "no lower");
    press(cx, "up right");
    assert!((value(cx) - 0.1).abs() < 1e-6);
    press(cx, "down");
    assert!((value(cx) - 0.05).abs() < 1e-6);
    press(cx, "secondary-up");
    assert!((value(cx) - 0.05).abs() < 1e-6, "a shortcut's");
}

/// Faders in a column of a height, one that grows and one that doesn't.
struct Column(f32);

impl Render for Column {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let column = |fader| div().h(px(self.0)).flex().flex_col().child(fader);
        div()
            .flex()
            .child(column(Fader::new("grows", 0.5, Rc::default()).grow()))
            .child(column(Fader::new("stays", 0.5, Rc::default())))
    }
}

#[gpui::test]
fn it_grows_with_its_column_if_told_but_never_gets_shorter(cx: &mut TestAppContext) {
    cx.update(set_up);
    let (column, cx) = cx.add_window_view(|_, _| Column(400.));
    let resting = crate::theme::controls::FADER_HEIGHT[1];
    for (height, grown) in [(400., px(400.)), (100., resting), (900., px(900.))] {
        column.update(cx, |column, cx| {
            column.0 = height;
            cx.notify();
        });
        cx.run_until_parked();
        let fader = find(cx, "grows");
        assert_eq!(fader.size.height, grown);
        assert_eq!(find(cx, "stays").size.height, resting);
        let knob = find(cx, "grows-knob").center().y;
        assert!((knob - fader.center().y).abs() < px(1.), "in the middle");
    }
}
