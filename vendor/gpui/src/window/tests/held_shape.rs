//! Plays: a window in the shape it holds, however the user drags it.

use super::*;
use crate::{Context, Empty, IntoElement, Render, TestAppContext, VisualTestContext};

/// Twice as wide as it's tall, under a toolbar 40 tall, with 10 of gaps
/// across.
const SHAPE: HeldShape = HeldShape {
    ratio: 2.,
    base: size(px(10.), px(40.)),
    min: size(px(110.), px(60.)),
};
/// A size with it.
const START: Size<Pixels> = size(px(410.), px(240.));

fn holding(shape: HeldShape) -> ShapeHold {
    let mut hold = ShapeHold::default();
    hold.hold(Some(shape));
    hold
}

/// Dragged from `START` to each of `asked` in turn: how big it is after
/// each, a side not dragged asked to be as long as at the start, or as it
/// is, as `follows` says.
fn dragged(
    hold: &mut ShapeHold,
    asked: &[(Option<f32>, Option<f32>)],
    follows: bool,
) -> Vec<Size<Pixels>> {
    let mut now = START;
    asked
        .iter()
        .map(|&(width, height)| {
            let rest = if follows { now } else { START };
            let to = size(width.map_or(rest.width, px), height.map_or(rest.height, px));
            now = hold.resized(now, to, None);
            now
        })
        .collect()
}

#[test]
fn a_width_and_its_height_are_each_others() {
    assert_eq!(SHAPE.width_at(px(240.)), px(410.));
    assert_eq!(SHAPE.height_at(px(410.)), px(240.));
}

#[test]
fn a_side_dragged_leads_and_the_other_follows() {
    let wider = [size(px(610.), px(340.)), size(px(210.), px(140.))];
    for follows in [false, true] {
        let across = [(Some(610.), None), (Some(210.), None)];
        assert_eq!(dragged(&mut holding(SHAPE), &across, follows), wider);
        let down = [(None, Some(340.)), (None, Some(140.))];
        assert_eq!(dragged(&mut holding(SHAPE), &down, follows), wider);
    }
}

#[test]
fn a_side_dragged_back_to_where_it_was_goes_back() {
    let there_and_back = [(Some(610.), None), (Some(410.), None)];
    for follows in [false, true] {
        let mut hold = holding(SHAPE);
        let sizes = dragged(&mut hold, &there_and_back, follows);
        assert_eq!(sizes.last(), Some(&START), "{follows}");
    }
}

#[test]
fn a_corner_stays_by_the_pointer() {
    // On the shape's line already, it's there.
    let mut hold = holding(SHAPE);
    let there = dragged(&mut hold, &[(Some(610.), Some(340.))], false);
    assert_eq!(there, [size(px(610.), px(340.))]);
    // Off it, at the nearest of its line: neither side alone leads.
    let mut hold = holding(SHAPE);
    let off = dragged(&mut hold, &[(Some(610.), Some(240.5))], false)[0];
    assert_eq!(off, size(px(610.), px(340.)), "as good as across alone");
    let off = dragged(&mut hold, &[(Some(610.), Some(440.))], false)[0];
    assert_eq!(off, size(px(650.), px(360.)));
}

#[test]
fn a_window_is_no_smaller_than_it_can_be_in_its_shape() {
    let mut hold = holding(SHAPE);
    let tiny = dragged(&mut hold, &[(Some(20.), None), (Some(-50.), None)], false);
    // As narrow as it can be, it's taller than the least it can be.
    assert_eq!(tiny, [size(px(110.), px(90.)); 2]);
}

#[test]
fn a_window_is_no_bigger_than_its_screen_in_its_shape() {
    let mut hold = holding(SHAPE);
    let screen = Some(size(px(1000.), px(340.)));
    let to = size(px(900.), START.height);
    assert_eq!(hold.resized(START, to, screen), size(px(610.), px(340.)));
    // On one too small for the least it can be, that's what it is.
    let mut hold = holding(SHAPE);
    let screen = Some(size(px(50.), px(50.)));
    assert_eq!(hold.resized(START, to, screen), size(px(110.), px(90.)));
}

#[test]
fn asked_for_no_other_size_it_stays() {
    let mut hold = holding(SHAPE);
    // Another shape than it holds, as before it's sized for it.
    let now = size(px(500.), px(500.));
    assert_eq!(hold.resized(now, now, None), now);
}

#[test]
fn let_go_another_side_leads() {
    let mut hold = holding(SHAPE);
    let wide = dragged(&mut hold, &[(Some(610.), None)], false)[0];
    hold.let_go();
    let to = size(wide.width, px(140.));
    assert_eq!(hold.resized(wide, to, None), size(px(210.), px(140.)));
}

/// Draws nothing.
struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// A window the user drags is any size, till it holds a shape, and again
/// once it holds none.
#[crate::test]
fn a_window_holds_a_shape_from_when_its_told_to_till_its_told_not_to(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Blank);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let square = size(px(500.), px(500.));
    let mut dragged_to = |shape: Option<Option<HeldShape>>, to: Size<Pixels>| {
        if let Some(shape) = shape {
            cx.update(|window, _| window.hold_shape(shape));
        }
        cx.simulate_drag_resize(&[to]);
        cx.update(|window, _| window.viewport_size())
    };
    assert_eq!(dragged_to(None, square), square);
    let wider = size(px(610.), square.height);
    let held = size(px(610.), px(340.));
    assert_eq!(dragged_to(Some(Some(SHAPE)), wider), held);
    assert_eq!(dragged_to(Some(None), square), square);
}
