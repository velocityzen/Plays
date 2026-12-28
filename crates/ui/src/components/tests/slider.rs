//! A slider's tip, on a slider across a window of its own, and a slider
//! by keyboard, in a window Tab goes through.

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    Context, Modifiers, MouseButton, MouseExitEvent, Pixels, Point, TestAppContext,
    VisualTestContext, Window, div, point, px,
};

use super::{ComponentSize, Slide, Slider};
use crate::testing::{find, open_tabbed, painted, press, ringed, set_up, shows};
use crate::theme::controls::SLIDER_KNOB;
use crate::theme::menu;

/// A slider across the window, whose tip says where along it the mouse
/// is, but nothing over its last tenth.
struct Bar(Rc<Cell<bool>>);

impl Render for Bar {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().items_center().child(
            Slider::new("bar", 0.5, self.0.clone())
                .tip(|at| (at < 0.9).then(|| format!("{:.0} of 100", at * 100.).into())),
        )
    }
}

/// The app as it starts, with a window of just the slider, in front.
fn open(cx: &mut TestAppContext) -> &mut VisualTestContext {
    cx.update(set_up);
    let (_, cx) = cx.add_window_view(|_, _| Bar(Rc::default()));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx
}

fn move_to(cx: &mut VisualTestContext, to: Point<Pixels>, button: Option<MouseButton>) {
    cx.simulate_mouse_move(to, button, Modifiers::none());
    cx.run_until_parked();
}

/// The lines of text drawn in the tip.
fn tip_lines(cx: &mut VisualTestContext) -> Vec<String> {
    let tip = find(cx, "bar-tip");
    painted(cx)
        .into_iter()
        .filter(|(_, at)| tip.contains(&at.center()))
        .map(|(text, _)| text.to_string())
        .collect()
}

#[gpui::test]
fn its_tip_says_in_a_line_over_the_mouse_what_its_given_for_that_point(cx: &mut TestAppContext) {
    let cx = open(cx);
    let bar = find(cx, "bar");

    move_to(cx, bar.center(), None);
    assert_eq!(tip_lines(cx), ["50 of 100"]);
    let tip = find(cx, "bar-tip");
    assert!(
        (tip.center().x - bar.center().x).abs() <= px(1.),
        "{tip:?} is centered over the mouse"
    );
    assert!(tip.bottom() < bar.top(), "{tip:?} is over the slider");

    // At the start, by the window's edge, it's kept inside the window;
    // at the end, it says nothing.
    move_to(cx, point(bar.left(), bar.center().y), None);
    assert_eq!(tip_lines(cx), ["0 of 100"]);
    let tip = find(cx, "bar-tip");
    assert!(tip.left() >= menu::WINDOW_MARGIN, "{tip:?}");
    move_to(cx, point(bar.right() - px(1.), bar.center().y), None);
    assert!(!shows(cx, "bar-tip"));
}

#[gpui::test]
fn its_tip_shows_while_the_mouse_is_over_it_or_drags_it(cx: &mut TestAppContext) {
    let cx = open(cx);
    let bar = find(cx, "bar");
    let above = |x: Pixels| point(x, bar.top() - bar.size.height * 3.);

    move_to(cx, above(bar.center().x), None);
    assert!(!shows(cx, "bar-tip"), "off it");
    move_to(cx, bar.center(), None);
    assert!(
        cx.debug_bounds("bar-tip").is_some(),
        "drawn as the mouse moves, though nothing else draws the window again"
    );
    cx.simulate_event(MouseExitEvent {
        position: bar.center(),
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    cx.run_until_parked();
    assert!(!shows(cx, "bar-tip"), "out of the window");

    // Dragged, it follows the knob off the slider too, until let go.
    move_to(cx, bar.center(), None);
    cx.simulate_mouse_down(bar.center(), MouseButton::Left, Modifiers::none());
    let x = bar.left() + bar.size.width * 0.25;
    move_to(cx, above(x), Some(MouseButton::Left));
    let tip = find(cx, "bar-tip");
    assert!((tip.center().x - x).abs() <= px(1.), "{tip:?}");
    cx.simulate_mouse_up(above(x), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(!shows(cx, "bar-tip"), "let go off it");
}

/// Sliders across the window at `.0`, loaded from `.1` to `.2`.
struct Loaded(f32, f32, f32);

impl Render for Loaded {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let &mut Self(value, from, to) = self;
        div()
            .size_full()
            .child(Slider::new("bar", value, Rc::default()).loaded(from..to))
    }
}

/// Where along a slider at `value` what's loaded `from` one point `to`
/// another is drawn, from 0 to 1, if it is.
fn loaded_drawn((value, from, to): (f32, f32, f32), cx: &mut TestAppContext) -> Option<(f32, f32)> {
    let (_, cx) = cx.add_window_view(|_, _| Loaded(value, from, to));
    cx.run_until_parked();
    let bar = find(cx, "bar");
    let drawn = cx.debug_bounds("loaded")?;
    let along = |x: Pixels| ((x - bar.left()) / bar.size.width * 100.).round() / 100.;
    assert!(drawn.top() >= bar.top() && drawn.bottom() <= bar.bottom());
    Some((along(drawn.left()), along(drawn.right())))
}

#[gpui::test]
fn what_s_loaded_is_drawn_from_where_it_starts_to_where_it_ends(cx: &mut TestAppContext) {
    cx.update(set_up);
    assert_eq!(loaded_drawn((0.25, 0.25, 0.5), cx), Some((0.25, 0.5)));
    assert_eq!(loaded_drawn((0., 0., 1.), cx), Some((0., 1.)));
    // Dragged elsewhere, the knob leaves it where it is.
    assert_eq!(loaded_drawn((0.9, 0.25, 0.5), cx), Some((0.25, 0.5)));
    // No farther than the slider goes.
    assert_eq!(loaded_drawn((0.5, 0.5, 1.75), cx), Some((0.5, 1.)));
    assert_eq!(loaded_drawn((0.5, 0.5, f32::INFINITY), cx), Some((0.5, 1.)));
    for nothing in [(0.5, 0.5), (0.5, 0.25), (1.25, 1.5), (0.5, f32::NAN)] {
        let (from, to) = nothing;
        assert_eq!(loaded_drawn((0.5, from, to), cx), None, "{nothing:?}");
    }
}

/// A slider across the window at this value, which shows how far over its
/// end that is.
struct Over(f32);

impl Render for Over {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(Slider::new("bar", self.0, Rc::default()).shows_over())
    }
}

/// A slider across the window at this value, whose zero is in its middle.
struct Gain(f32);

impl Render for Gain {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(Slider::new("bar", self.0, Rc::default()).zero(0.5))
    }
}

#[gpui::test]
fn its_filled_between_its_zero_and_the_knob(cx: &mut TestAppContext) {
    cx.update(set_up);
    for value in [0., 0.2, 0.5, 0.7, 1.] {
        let (_, cx) = cx.add_window_view(|_, _| Gain(value));
        cx.run_until_parked();
        let middle = find(cx, "bar").center().x;
        let knob = find(cx, "bar-knob").center().x;
        let Some(filled) = cx.debug_bounds("filled") else {
            assert_eq!(value, 0.5, "nothing to fill at zero alone");
            continue;
        };
        let near = |x: Pixels, to: Pixels| (x - to).abs() < px(1.);
        assert!(near(filled.left(), middle.min(knob)), "{value}: {filled:?}");
        assert!(
            near(filled.right(), middle.max(knob)),
            "{value}: {filled:?}"
        );
    }
}

#[gpui::test]
fn how_far_a_value_is_over_its_end_fills_it_again_from_the_left(cx: &mut TestAppContext) {
    cx.update(set_up);
    let shown = [
        (0.5, None),
        (1., None),
        (f32::NAN, None),
        (1.25, Some(0.25)),
        (2., Some(1.)),
        (9., Some(1.)),
    ];
    for (value, over) in shown {
        let (_, cx) = cx.add_window_view(|_, _| Over(value));
        cx.run_until_parked();
        let bar = find(cx, "bar");
        let drawn = cx.debug_bounds("over").map(|drawn| {
            assert_eq!(drawn.left(), bar.left());
            (drawn.size.width / bar.size.width * 100.).round() / 100.
        });
        assert_eq!(drawn, over, "at {value}");
        if value >= 1. {
            let knob = find(cx, "bar-knob");
            assert_eq!(knob.right(), bar.right(), "its knob stays at the end");
        }
    }
}

/// A slider across the window, whose tip says what `said` makes of
/// where along it the mouse is.
struct Saying(fn(f32) -> String, Rc<Cell<bool>>);

impl Render for Saying {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let said = self.0;
        div()
            .size_full()
            .flex()
            .items_center()
            .child(Slider::new("bar", 0.5, self.1.clone()).tip(move |at| Some(said(at).into())))
    }
}

/// Over a slider whose tip says what `said` makes of where the mouse is,
/// in text the machine's fonts draw, what it says at each of `points`
/// along it, from 0 to 1, how wide that's drawn, and where it's centered
/// from the mouse.
fn tips_saying(said: fn(f32) -> String, points: &[f32]) -> Vec<(String, Pixels, Pixels)> {
    let mut app = TestAppContext::with_native_text();
    app.update(set_up);
    let (_, cx) = app.add_window_view(|_, _| Saying(said, Rc::default()));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let bar = find(cx, "bar");
    let inset = ComponentSize::Medium.pick(SLIDER_KNOB) / 2.;
    (points.iter())
        .map(|&at| {
            let x = bar.left() + inset + (bar.size.width - inset * 2.) * at;
            move_to(cx, point(x, bar.center().y), None);
            let tip = find(cx, "bar-tip");
            let (text, line) = (painted(cx).into_iter())
                .find(|(_, line)| tip.contains(&line.center()))
                .expect("a line in the tip");
            (text.to_string(), line.size.width, tip.center().x - x)
        })
        .collect()
}

/// The digit a tenth of the way along `at` is in, four times.
fn tenths(at: f32) -> String {
    ((at * 10.).floor() as u32).to_string().repeat(4)
}

#[test]
fn its_tip_s_digits_are_as_wide_as_each_other_so_it_stays_put_as_they_change() {
    let tips = tips_saying(tenths, &[0.05, 0.15, 0.45, 0.85, 0.5, 0.75]);
    let said: Vec<_> = tips.iter().map(|(text, ..)| text.as_str()).collect();
    assert_eq!(said, ["0000", "1111", "4444", "8888", "5555", "7777"]);
    let (_, wide, _) = tips[0];
    assert!(wide > px(0.), "drawn");
    for (text, width, off) in &tips {
        assert!(
            (*width - wide).abs() < px(0.01),
            "{text}: {width:?}, not {wide:?}"
        );
        assert!(
            off.abs() <= px(1.),
            "{text}: centered over the mouse, not {off:?} off"
        );
    }
}

#[test]
fn its_tip_s_letters_keep_their_own_widths_and_by_the_window_s_edge_its_digits_theirs() {
    // Only digits are even: what it says in words is in the UI's font as
    // it's drawn everywhere else.
    let words = tips_saying(
        |at| (if at < 0.5 { "iiii" } else { "MMMM" }).into(),
        &[0.25, 0.75],
    );
    assert!(words[0].1 < words[1].1 * 0.5, "{words:?}");
    // Kept inside the window at its ends, they're still as wide.
    let ends = tips_saying(tenths, &[0.0, 0.15, 0.95, 0.99]);
    for (text, width, _) in &ends {
        assert!((*width - ends[0].1).abs() < px(0.01), "{text}: {ends:?}");
    }
    assert_eq!(ends[0].0, "0000");
    assert_eq!(ends[3].0, "9999");
}

/// A slider across the window that stays where it's moved to, noting each
/// change: where to, and whether it let go there.
struct Kept {
    value: f32,
    changes: Vec<(f32, bool)>,
}

impl Render for Kept {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().items_center().p_4().child(
            Slider::new("bar", self.value, Rc::default()).on_change(cx.listener(
                |this, event: &super::SliderEvent, _, cx| {
                    this.value = event.value;
                    this.changes.push((event.value, event.slide == Slide::End));
                    cx.notify();
                },
            )),
        )
    }
}

#[gpui::test]
fn arrows_move_it_a_step_letting_go_there_as_far_as_its_ends(cx: &mut TestAppContext) {
    let (view, cx) = open_tabbed(cx, |_, _| Kept {
        value: 0.5,
        changes: Vec::new(),
    });
    let value = |cx: &mut VisualTestContext| view.read_with(cx, |kept, _| kept.value);
    let near = |a: f32, b: f32| (a - b).abs() < 1e-4;

    press(cx, "tab");
    assert_eq!(
        ringed(cx, &["bar", "bar-knob"]),
        Some("bar-knob"),
        "the ring round its knob"
    );
    press(cx, "right");
    assert!(near(value(cx), 0.55), "{}", value(cx));
    press(cx, "left left");
    assert!(near(value(cx), 0.45), "{}", value(cx));
    press(cx, "up");
    assert!(near(value(cx), 0.5), "↑ as →: {}", value(cx));
    press(cx, "down");
    assert!(near(value(cx), 0.45), "↓ as ←: {}", value(cx));
    let changes = view.read_with(cx, |kept, _| kept.changes.clone());
    assert_eq!(changes.len(), 5);
    assert!(changes.iter().all(|&(_, end)| end), "each let go there");

    view.update(cx, |kept, cx| {
        kept.value = 0.98;
        cx.notify();
    });
    press(cx, "right");
    assert_eq!(value(cx), 1., "as far as its end");
    press(cx, "right shift-left");
    assert_eq!(value(cx), 1., "and no further, nor with a modifier");
    assert_eq!(view.read_with(cx, |kept, _| kept.changes.len()), 6);
}

/// A point near a notch is the notch: the nearest within how near, the
/// first of two as near; a point not near one is itself.
#[test]
fn a_point_near_a_notch_is_the_notch() {
    let notches = [0.3, 0.5, 0.7];
    assert_eq!(super::snapped(0.32, &notches, 0.05), 0.3);
    assert_eq!(super::snapped(0.28, &notches, 0.05), 0.3);
    assert_eq!(super::snapped(0.46, &notches, 0.05), 0.5);
    assert_eq!(super::snapped(0.36, &notches, 0.05), 0.36, "not near");
    assert_eq!(super::snapped(0.42, &notches, 0.15), 0.5, "the nearer");
    assert_eq!(super::snapped(0.38, &notches, 0.15), 0.3, "the nearer");
    assert_eq!(
        super::snapped(0.5, &[0.25, 0.75], 0.25),
        0.25,
        "the first as near"
    );
    assert_eq!(
        super::snapped(0.5, &[0.75], 0.25),
        0.75,
        "as near as can be"
    );
    assert_eq!(super::snapped(0.3, &[], 0.1), 0.3, "no notch");
}

/// Two sliders with notches at 0.3 and 0.7, whose tips say where they
/// are, in hundredths: "snapping", which snaps within 6 px, and "free",
/// which doesn't. What each was set to, and whether it was let go there;
/// and whether each is dragged.
/// Where the notches of `Notched`'s sliders are.
const NOTCHES: [f32; 2] = [0.3, 0.7];

struct Notched {
    changes: Vec<(&'static str, f32, bool)>,
    dragging: [Rc<Cell<bool>>; 2],
}

impl Render for Notched {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let slider = |id: &'static str, dragging: &Rc<Cell<bool>>, cx: &mut Context<Self>| {
            Slider::new(id, 0.5, dragging.clone())
                .notches(NOTCHES.to_vec())
                // Says whether it's exactly on a notch.
                .tip(|at| {
                    let on = if NOTCHES.contains(&at) { " on" } else { "" };
                    Some(format!("{:.0}{on}", at * 100.).into())
                })
                .on_change(cx.listener(move |this, event: &super::SliderEvent, _, cx| {
                    let end = event.slide == Slide::End;
                    this.changes.push((id, event.value, end));
                    cx.notify();
                }))
        };
        let [snapping, free] = self.dragging.clone();
        let snapping = slider("snapping", &snapping, cx).snap(NOTCHES.to_vec(), px(6.));
        let free = slider("free", &free, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .gap_16()
            .p_4()
            .child(snapping)
            .child(free)
    }
}

/// Where along the slider `id` its knob's center is at `share`, moved on
/// by `by`.
fn along(cx: &mut VisualTestContext, id: &'static str, share: f32, by: Pixels) -> Point<Pixels> {
    let bounds = find(cx, id);
    let inset = ComponentSize::Medium.pick(SLIDER_KNOB) / 2.;
    let travel = bounds.size.width - inset * 2.;
    point(
        bounds.left() + inset + travel * share + by,
        bounds.center().y,
    )
}

/// Pressed or dragged within 6 px of a notch, a slider that snaps is on
/// the notch, and its tip is of it; further, it's where the mouse is. One
/// that doesn't snap is where the mouse is, however near.
#[gpui::test]
fn near_a_notch_one_that_snaps_is_on_it(cx: &mut TestAppContext) {
    cx.update(set_up);
    let (view, cx) = cx.add_window_view(|_, _| Notched {
        changes: Vec::new(),
        dragging: Default::default(),
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    let last = |cx: &mut VisualTestContext| {
        view.read_with(cx, |notched, _| *notched.changes.last().expect("a change"))
    };
    let left = Some(MouseButton::Left);

    let at = along(cx, "snapping", 0.3, px(5.));
    move_to(cx, at, None);
    assert_eq!(tip(cx, "snapping"), ["30 on"]);
    let at = along(cx, "snapping", 0.3, px(9.));
    move_to(cx, at, None);
    let [said] = &tip(cx, "snapping")[..] else {
        panic!("one line")
    };
    assert!(!said.ends_with("on"), "not near: {said}");
    let at = along(cx, "snapping", 0.3, px(5.));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    assert_eq!(last(cx), ("snapping", 0.3, false));
    let at = along(cx, "snapping", 0.3, px(-9.));
    move_to(cx, at, left);
    let (_, value, _) = last(cx);
    assert!(value < 0.3, "not near: {value}");
    let at = along(cx, "snapping", 0.7, px(-6.));
    move_to(cx, at, left);
    assert_eq!(last(cx), ("snapping", 0.7, false));
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    assert_eq!(last(cx), ("snapping", 0.7, true));

    let at = along(cx, "free", 0.3, px(2.));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    let (id, value, _) = last(cx);
    assert_eq!(id, "free");
    assert!(value > 0.3, "{value}");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
}

/// The lines of text drawn in the tip of the slider `id`.
fn tip(cx: &mut VisualTestContext, id: &'static str) -> Vec<String> {
    let tip = find(cx, format!("{id}-tip").leak());
    painted(cx)
        .into_iter()
        .filter(|(_, at)| tip.contains(&at.center()))
        .map(|(text, _)| text.to_string())
        .collect()
}

/// A slider half full, with the part `.0` says marked.
struct Marked((Option<f32>, Option<f32>), bool);

impl Render for Marked {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let (start, end) = self.0;
        div().size_full().p_4().child(
            Slider::new("bar", 0.5, Rc::default())
                .part(start, end)
                .part_dimmed(self.1),
        )
    }
}

#[gpui::test]
fn a_part_is_marked_where_it_starts_and_ends(cx: &mut TestAppContext) {
    cx.update(set_up);
    let (view, cx) = cx.add_window_view(|_, _| Marked((Some(0.25), Some(0.75)), false));
    cx.run_until_parked();
    let near = |a: Pixels, b: Pixels| (a - b).abs() <= px(1.);
    for (name, share) in [("part-start", 0.25), ("part-end", 0.75)] {
        let at = along(cx, "bar", share, px(0.));
        let mark = find(cx, name);
        assert!(near(mark.center().x, at.x), "{name}: {mark:?}, not {at:?}");
        assert!(near(mark.center().y, at.y), "{name}: {mark:?}, not {at:?}");
    }
    let (start, end, part) = (
        find(cx, "part-start"),
        find(cx, "part-end"),
        find(cx, "part"),
    );
    assert!(near(part.left(), start.center().x) && near(part.right(), end.center().x));

    // With one end alone, that alone; dimmed, both ends but nothing between.
    let mut marked = |part, dimmed| {
        view.update(cx, |view, cx| {
            (view.0, view.1) = (part, dimmed);
            cx.notify();
        });
        cx.run_until_parked();
        ["part-start", "part-end", "part"].map(|mark| shows(cx, mark))
    };
    assert_eq!(marked((Some(0.25), None), false), [true, false, false]);
    assert_eq!(marked((None, Some(0.75)), false), [false, true, false]);
    assert_eq!(marked((None, None), false), [false; 3]);
    let both = (Some(0.25), Some(0.75));
    assert_eq!(marked(both, true), [true, true, false]);
    assert_eq!(marked(both, false), [true; 3]);

    // Past the track, it's kept on it.
    view.update(cx, |view, cx| {
        view.0 = (Some(-1.0), Some(2.0));
        cx.notify();
    });
    cx.run_until_parked();
    let bar = find(cx, "bar");
    let (start, end) = (find(cx, "part-start"), find(cx, "part-end"));
    assert!(start.left() >= bar.left() && end.right() <= bar.right());
}
