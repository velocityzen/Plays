use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    Background, Context, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext,
    Window, div, point, px,
};

use super::{DRAG_STARTS, Part, PartDrag, PartEnd, PartEvent, taken};
use crate::components::{ComponentSize, Slide, Slider, SliderEvent};
use crate::testing::{drag_from, find, hold_from, painted, set_up, shows};
use crate::theme::Theme;
use crate::theme::controls::{METER_HEIGHT, SLIDER_DOT, SLIDER_DOT_DRAGGED, SLIDER_KNOB};

/// The furthest left its end goes, while the start is left of that.
const LEAST_END: f32 = 0.4;

/// A slider with a part marked, whose dots go where they're dragged, the
/// end no further left than `LEAST_END`. A start dragged past the end is
/// the end from there on.
struct Parted {
    value: f32,
    part: Part,
    dimmed: bool,
    drag: PartDrag,
    dragging: Rc<Cell<bool>>,
    /// What the drags of its dots reported, and those of its knob.
    dots: Vec<PartEvent>,
    knob: Vec<SliderEvent>,
}

impl Render for Parted {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().flex().items_center().p_4().child(
            Slider::new("bar", self.value, self.dragging.clone())
                .part(self.part.0, self.part.1)
                .part_dimmed(self.dimmed)
                .on_part_change(
                    self.drag.clone(),
                    cx.listener(|this, event: &PartEvent, _, cx| {
                        this.dots.push(*event);
                        match (event.end, this.part) {
                            (PartEnd::Start, (_, Some(end))) if event.value > end => {
                                this.part = (Some(end), Some(event.value));
                                this.drag.switch_ends();
                            }
                            (PartEnd::Start, _) => this.part.0 = Some(event.value),
                            (PartEnd::End, _) => this.part.1 = Some(event.value.max(LEAST_END)),
                        }
                        cx.notify();
                    }),
                )
                .tip(|at| Some(format!("{:.0}", at * 100.).into()))
                .on_change(cx.listener(|this, event: &SliderEvent, _, cx| {
                    this.knob.push(*event);
                    this.value = event.value;
                    cx.notify();
                })),
        )
    }
}

/// A window with the slider, from a quarter to three quarters marked, and
/// its knob in the middle.
fn open(cx: &mut TestAppContext) -> (gpui::Entity<Parted>, &mut VisualTestContext) {
    cx.update(set_up);
    let (view, cx) = cx.add_window_view(|_, _| Parted {
        value: 0.5,
        part: (Some(0.25), Some(0.75)),
        dimmed: false,
        drag: PartDrag::default(),
        dragging: Rc::default(),
        dots: Vec::new(),
        knob: Vec::new(),
    });
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    (view, cx)
}

/// How far the knob's center goes, from one end to the other.
fn travel(cx: &mut VisualTestContext) -> Pixels {
    find(cx, "bar").size.width - ComponentSize::Medium.pick(SLIDER_KNOB)
}

fn right_by(by: Pixels) -> Point<Pixels> {
    point(by, px(0.))
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

/// The number in the slider's tip.
fn tip(cx: &mut VisualTestContext) -> String {
    let tip = find(cx, "bar-tip");
    painted(cx)
        .into_iter()
        .find(|(_, at)| tip.contains(&at.center()))
        .map(|(text, _)| text.to_string())
        .expect("a tip")
}

/// Where the track is filled, from and to, if it is anywhere.
fn filled(cx: &mut VisualTestContext) -> Option<(Pixels, Pixels)> {
    let bar = ComponentSize::Medium.pick(METER_HEIGHT);
    cx.update(|window, cx| {
        let fill = Background::from(Theme::get(window, cx).accent);
        let mut fills = (window.painted_quads().into_iter())
            .filter(|(at, color)| at.size.height == bar && *color == fill)
            .map(|(at, _)| (at.left(), at.right()))
            .filter(|(left, right)| left < right);
        let filled = fills.next();
        assert_eq!(fills.next(), None, "in one piece");
        filled
    })
}

#[test]
fn a_press_takes_the_nearest_dot_but_the_knob_lies_over_them() {
    let (start, end) = ((PartEnd::Start, px(100.)), (PartEnd::End, px(110.)));
    let far = (px(300.), px(5.));
    let at = |mouse: f32, knob| taken(px(mouse), &[start, end], knob, px(8.));
    assert_eq!(at(91., far), None);
    assert_eq!(at(92., far), Some(start));
    assert_eq!(at(104., far), Some(start));
    assert_eq!(at(106., far), Some(end));
    assert_eq!(at(118., far), Some(end));
    assert_eq!(at(119., far), None);
    assert_eq!(at(101., (px(100.), px(5.))), None, "on the knob");
    assert_eq!(at(94., (px(100.), px(5.))), Some(start), "beside it");

    // Both in one place, either can still be dragged away from the other.
    let both = [(PartEnd::Start, px(100.)), (PartEnd::End, px(100.))];
    let at = |mouse: f32| taken(px(mouse), &both, far, px(8.)).map(|(end, _)| end);
    assert_eq!(at(97.), Some(PartEnd::Start));
    assert_eq!(at(103.), Some(PartEnd::End));
    assert_eq!(taken(px(100.), &[], far, px(8.)), None);
}

#[gpui::test]
fn its_dots_are_round_and_the_one_held_is_larger(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let [rest, held] = [SLIDER_DOT, SLIDER_DOT_DRAGGED].map(|dot| ComponentSize::Medium.pick(dot));
    let widths = |cx: &mut VisualTestContext| {
        ["part-start", "part-end"].map(|dot| {
            let dot = find(cx, dot).size;
            assert_eq!(dot.width, dot.height, "round");
            dot.width
        })
    };
    assert_eq!(widths(cx), [rest, rest]);
    let from = find(cx, "part-end").center();
    let at = hold_from(cx, from, right_by(px(20.)));
    assert_eq!(widths(cx), [rest, held]);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(widths(cx), [rest, rest]);
}

#[gpui::test]
fn the_track_is_filled_from_the_start_of_its_part(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let mut fill = |value: f32, part: Part, dimmed: bool| {
        view.update(cx, |view, cx| {
            (view.value, view.part, view.dimmed) = (value, part, dimmed);
            cx.notify();
        });
        cx.run_until_parked();
        let knob = find(cx, "bar-knob").center().x;
        let start = part.0.map(|_| find(cx, "part-start").center().x);
        (filled(cx), start, knob, find(cx, "bar").left())
    };
    let near = |a: Pixels, b: Pixels| (a - b).abs() <= px(1.);

    // In the part and past it, up to the knob, and nothing left of the part.
    for value in [0.5, 0.75, 0.9] {
        for part in [(Some(0.25), Some(0.75)), (Some(0.0), Some(0.75))] {
            let (filled, start, knob, _) = fill(value, part, false);
            let (from, to) = filled.expect("filled");
            assert!(near(from, start.unwrap()), "{value} {part:?}: {from:?}");
            assert!(near(to, knob), "{value} {part:?}: {to:?}");
        }
    }
    // Before the part and at its start, nothing is filled.
    for value in [0.0, 0.1, 0.25] {
        let (filled, ..) = fill(value, (Some(0.25), Some(0.75)), false);
        assert_eq!(filled, None, "{value}");
    }
    // A part that does nothing, or that has one end, leaves the fill alone.
    for (part, dimmed) in [
        ((Some(0.25), Some(0.75)), true),
        ((Some(0.25), None), false),
        ((None, Some(0.75)), false),
        ((None, None), false),
    ] {
        let (filled, _, _, left) = fill(0.5, part, dimmed);
        let (from, _) = filled.expect("filled");
        assert!(near(from, left), "{part:?}, {dimmed}: {from:?}");
    }
}

#[gpui::test]
fn a_dot_dragged_follows_the_mouse_and_the_knob_stays(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let share = 40. / f32::from(travel(cx));
    for (dot, end, before) in [
        ("part-start", PartEnd::Start, 0.25),
        ("part-end", PartEnd::End, 0.75),
    ] {
        view.update(cx, |view, _| view.dots.clear());
        // Taken beside its center, it stays that far from the mouse.
        let from = find(cx, dot).center() + right_by(px(3.));
        drag_from(cx, from, right_by(px(40.)));
        view.read_with(cx, |view, _| {
            assert!(view.dots.iter().all(|event| event.end == end), "{dot}");
            let slides: Vec<Slide> = view.dots.iter().map(|event| event.slide).collect();
            assert_eq!(slides.first(), Some(&Slide::Start), "{dot}");
            assert_eq!(slides.last(), Some(&Slide::End), "{dot}");
            let ends = slides.iter().filter(|&&slide| slide == Slide::End);
            let starts = slides.iter().filter(|&&slide| slide == Slide::Start);
            assert_eq!((starts.count(), ends.count()), (1, 1), "{dot}");
            let last = view.dots.last().unwrap().value;
            assert!(near(last, before + share), "{dot}: {last}");
            assert!(!view.drag.is_dragging());
            assert!(view.knob.is_empty(), "{dot}: the knob stays");
        });
    }
}

/// It reports the other dot from there on, under the mouse all the way.
#[gpui::test]
fn a_dot_dragged_past_the_other_goes_on_as_the_other(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let from = find(cx, "part-start").center();
    let travel = travel(cx);
    let at = hold_from(cx, from, right_by(travel * 0.6));
    let widths = ["part-start", "part-end"].map(|dot| find(cx, dot).size.width);
    assert!(widths[1] > widths[0], "the one held is the end now");
    assert_eq!(tip(cx), "85");
    view.read_with(cx, |view, _| {
        assert_eq!(view.part.0, Some(0.75), "where the end was");
        assert!(view.drag.is_dragging());
    });
    let further = at + right_by(travel * 0.05);
    cx.simulate_mouse_move(further, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(further, MouseButton::Left, Modifiers::none());
    view.read_with(cx, |view, _| {
        let last = view.dots.last().unwrap();
        assert_eq!((last.end, last.slide), (PartEnd::End, Slide::End));
        assert!(near(last.value, 0.9), "{last:?}");
        assert_eq!(view.part.0, Some(0.75));
        assert!(!view.drag.is_dragging());
    });

    // With no dot held, there's nothing to switch.
    let drag = PartDrag::default();
    drag.switch_ends();
    assert!(!drag.is_dragging());
}

#[gpui::test]
fn a_dot_alone_at_the_end_is_dragged_too(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    view.update(cx, |view, cx| {
        view.part = (None, Some(0.75));
        cx.notify();
    });
    cx.run_until_parked();
    let from = find(cx, "part-end").center();
    let by = travel(cx) * 0.1;
    drag_from(cx, from, right_by(by));
    view.read_with(cx, |view, _| {
        assert_eq!(view.part.0, None);
        assert!(
            view.part.1.is_some_and(|end| near(end, 0.85)),
            "{:?}",
            view.part
        );
    });
}

#[gpui::test]
fn a_dot_only_clicked_moves_the_knob_to_it(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let at = find(cx, "part-end").center() + right_by(px(3.));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    // A hand is never quite still.
    let shaken = at + right_by(DRAG_STARTS);
    cx.simulate_mouse_move(shaken, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(shaken, MouseButton::Left, Modifiers::none());
    view.read_with(cx, |view, _| {
        assert!(view.dots.is_empty(), "{:?}", view.dots);
        let on_it = SliderEvent {
            value: 0.75,
            slide: Slide::End,
        };
        assert_eq!(view.knob, [on_it], "once");
    });

    // To the last digit, wherever it is, so it's never beside it.
    for step in 1_u8..40 {
        let at = f32::from(step) / 41.;
        view.update(cx, |view, cx| {
            (view.value, view.part) = (1., (Some(at), None));
            cx.notify();
        });
        cx.run_until_parked();
        let dot = find(cx, "part-start").center() + right_by(px(1.3));
        cx.simulate_mouse_down(dot, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(dot, MouseButton::Left, Modifiers::none());
        assert_eq!(view.read_with(cx, |view, _| view.value), at);
    }
}

#[gpui::test]
fn on_a_dot_the_knob_is_dragged_away_not_the_dot(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    view.update(cx, |view, cx| {
        view.value = 0.75;
        cx.notify();
    });
    cx.run_until_parked();
    let from = find(cx, "bar-knob").center();
    drag_from(cx, from, right_by(px(-40.)));
    view.read_with(cx, |view, _| {
        assert!(view.dots.is_empty());
        assert!(view.value < 0.75);
    });
}

/// Where the dot stops, not where the mouse goes on to.
#[gpui::test]
fn the_tip_is_of_the_dot_dragged(cx: &mut TestAppContext) {
    let (_, cx) = open(cx);
    let by = travel(cx) * -0.45;
    let from = find(cx, "part-end").center();
    let at = hold_from(cx, from, right_by(by));
    assert_eq!(tip(cx), "40");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(tip(cx), "30", "of the mouse again");
}

#[gpui::test]
fn a_button_let_go_unseen_ends_the_drag(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    let from = find(cx, "part-end").center();
    let at = hold_from(cx, from, right_by(px(20.)));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    view.read_with(cx, |view, _| {
        assert!(!view.drag.is_dragging());
        assert_eq!(view.dots.last().map(|event| event.slide), Some(Slide::End));
    });
}

#[gpui::test]
fn a_part_cleared_during_a_drag_lets_go(cx: &mut TestAppContext) {
    let (view, cx) = open(cx);
    for left in [(None, None), (Some(0.25), None)] {
        view.update(cx, |view, cx| {
            view.part = (Some(0.25), Some(0.75));
            cx.notify();
        });
        cx.run_until_parked();
        let from = find(cx, "part-end").center();
        let at = hold_from(cx, from, right_by(px(20.)));
        view.update(cx, |view, cx| {
            assert!(view.drag.is_dragging());
            view.part = left;
            view.dots.clear();
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!shows(cx, "part-end"));
        let further = at + right_by(px(20.));
        cx.simulate_mouse_move(further, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(further, MouseButton::Left, Modifiers::none());
        view.read_with(cx, |view, _| {
            assert!(!view.drag.is_dragging());
            assert!(view.dots.is_empty(), "{:?}", view.dots);
            assert_eq!(view.part, left);
        });
    }
}
