//! Plays: a window following the mouse, as `start_window_move` asks, and
//! the presses, releases and moves of the mouse the window hears meanwhile.

use super::*;
use crate::{
    Context, DispatchPhase, IntoElement, Modifiers, MouseDownEvent, MouseMoveEvent, Pixels, Point,
    Render, Styled, TestAppContext, VisualTestContext, canvas, point, px,
};
use std::{cell::RefCell, rc::Rc};

/// What the window heard of the mouse, and where.
#[derive(Debug, PartialEq)]
enum Heard {
    Press(MouseButton, Point<Pixels>),
    Release(MouseButton, Point<Pixels>),
    Move(Option<MouseButton>, Point<Pixels>),
}

/// Writes down what the window hears of the mouse, and counts the times
/// it's drawn.
#[derive(Default)]
struct Listening {
    heard: Rc<RefCell<Vec<Heard>>>,
    draws: Rc<RefCell<usize>>,
}

impl Render for Listening {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        *self.draws.borrow_mut() += 1;
        let heard = self.heard.clone();
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                let presses = heard.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, _| {
                    if phase == DispatchPhase::Bubble {
                        presses
                            .borrow_mut()
                            .push(Heard::Press(event.button, event.position));
                    }
                });
                let releases = heard.clone();
                window.on_mouse_event(move |event: &MouseUpEvent, phase, _, _| {
                    if phase == DispatchPhase::Bubble {
                        releases
                            .borrow_mut()
                            .push(Heard::Release(event.button, event.position));
                    }
                });
                let moves = heard;
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, _| {
                    if phase == DispatchPhase::Bubble {
                        moves
                            .borrow_mut()
                            .push(Heard::Move(event.pressed_button, event.position));
                    }
                });
            },
        )
        .size_full()
    }
}

/// A window, drawn, what it hears, and the times it's drawn.
fn listening(
    cx: &mut TestAppContext,
) -> (
    VisualTestContext,
    Rc<RefCell<Vec<Heard>>>,
    Rc<RefCell<usize>>,
) {
    let view = Listening::default();
    let (heard, draws) = (view.heard.clone(), view.draws.clone());
    let window = cx.add_window(|_, _| view);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.run_until_parked();
    (cx, heard, draws)
}

fn at(x: f32, y: f32) -> Point<Pixels> {
    point(px(x), px(y))
}

fn moving(cx: &mut VisualTestContext) -> (bool, bool) {
    cx.update(|window, _| (window.is_moving(), window.press_moved_window()))
}

/// Starting a move tells the platform window, marks the window moving and
/// its press as one that moved it, and draws it again.
#[crate::test]
fn starting_a_move_tells_the_platform_window_and_draws_again(cx: &mut TestAppContext) {
    let (mut cx, _, draws) = listening(cx);
    assert_eq!(moving(&mut cx), (false, false));
    let drawn = *draws.borrow();
    cx.update(|window, _| window.start_window_move());
    cx.run_until_parked();
    assert_eq!(cx.moves(), 1);
    assert_eq!(moving(&mut cx), (true, true));
    assert_eq!(*draws.borrow(), drawn + 1);
}

/// While the left button is down, the mouse moving is heard as it is, and
/// the window still moves. Its release ends the move, is heard as it is,
/// once, and draws the window again. The press still moved the window, as
/// its release is no click.
#[crate::test]
fn a_release_ends_a_move_and_is_heard_as_it_is(cx: &mut TestAppContext) {
    let (mut cx, heard, draws) = listening(cx);
    cx.update(|window, _| window.start_window_move());
    cx.run_until_parked();
    cx.simulate_mouse_move(at(5., 6.), MouseButton::Left, Modifiers::default());
    assert_eq!(moving(&mut cx), (true, true));
    let drawn = *draws.borrow();
    cx.simulate_mouse_up(at(7., 8.), MouseButton::Left, Modifiers::default());
    assert_eq!(moving(&mut cx), (false, true));
    assert_eq!(*draws.borrow(), drawn + 1);
    assert_eq!(
        *heard.borrow(),
        [
            Heard::Move(Some(MouseButton::Left), at(5., 6.)),
            Heard::Release(MouseButton::Left, at(7., 8.)),
        ]
    );
}

/// The system may keep the release to itself: the mouse moving with the
/// button up ends the move, and is heard after a release of the left
/// button there.
#[crate::test]
fn the_mouse_moving_with_the_button_up_ends_a_move_after_a_release_there(cx: &mut TestAppContext) {
    let (mut cx, heard, _) = listening(cx);
    cx.update(|window, _| window.start_window_move());
    cx.run_until_parked();
    cx.simulate_mouse_move(at(5., 6.), None, Modifiers::default());
    assert_eq!(moving(&mut cx), (false, true));
    assert_eq!(
        *heard.borrow(),
        [
            Heard::Release(MouseButton::Left, at(5., 6.)),
            Heard::Move(None, at(5., 6.)),
        ]
    );
}

/// A press ends a move too, and is heard after a release of the left
/// button there. It didn't move the window.
#[crate::test]
fn a_press_ends_a_move_after_a_release_there(cx: &mut TestAppContext) {
    let (mut cx, heard, _) = listening(cx);
    cx.update(|window, _| window.start_window_move());
    cx.run_until_parked();
    cx.simulate_mouse_down(at(5., 6.), MouseButton::Right, Modifiers::default());
    assert_eq!(moving(&mut cx), (false, false));
    assert_eq!(
        *heard.borrow(),
        [
            Heard::Release(MouseButton::Left, at(5., 6.)),
            Heard::Press(MouseButton::Right, at(5., 6.)),
        ]
    );
}

/// The press that moved the window did so till the mouse is pressed
/// again, whatever else it does meanwhile.
#[crate::test]
fn a_press_moved_the_window_till_the_mouse_is_pressed_again(cx: &mut TestAppContext) {
    let (mut cx, _, _) = listening(cx);
    cx.update(|window, _| window.start_window_move());
    cx.run_until_parked();
    cx.simulate_mouse_up(at(5., 6.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(at(7., 8.), None, Modifiers::default());
    cx.simulate_mouse_up(at(7., 8.), MouseButton::Left, Modifiers::default());
    assert_eq!(moving(&mut cx), (false, true));
    cx.simulate_mouse_down(at(7., 8.), MouseButton::Left, Modifiers::default());
    assert_eq!(moving(&mut cx), (false, false));
}

/// With no move, the mouse is heard as it is, with no release made up,
/// and the window isn't drawn again for it.
#[crate::test]
fn with_no_move_the_mouse_is_heard_as_it_is(cx: &mut TestAppContext) {
    let (mut cx, heard, draws) = listening(cx);
    let drawn = *draws.borrow();
    cx.simulate_mouse_move(at(5., 6.), None, Modifiers::default());
    cx.simulate_mouse_down(at(5., 6.), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at(7., 8.), MouseButton::Left, Modifiers::default());
    assert_eq!(moving(&mut cx), (false, false));
    assert_eq!(cx.moves(), 0);
    assert_eq!(*draws.borrow(), drawn);
    assert_eq!(
        *heard.borrow(),
        [
            Heard::Move(None, at(5., 6.)),
            Heard::Press(MouseButton::Left, at(5., 6.)),
            Heard::Release(MouseButton::Left, at(7., 8.)),
        ]
    );
}

/// The mouse rests on the screen as the window goes elsewhere under it, so
/// it's elsewhere in the window, or off it. macOS doesn't say so.
#[cfg(target_os = "macos")]
#[crate::test]
fn a_mouse_at_rest_is_found_where_the_window_went_from_under_it(cx: &mut TestAppContext) {
    let (mut cx, _, _) = listening(cx);
    cx.simulate_mouse_move(at(50., 60.), None, Modifiers::default());
    let moved = |cx: &mut VisualTestContext, x: f32, y: f32| {
        cx.update(|window, _| {
            let mut bounds = window.bounds();
            bounds.origin += at(x, y);
            window.set_frame(bounds);
        });
        // Told of it, at the size it has.
        let size = cx.update(|window, _| window.viewport_size());
        cx.simulate_resize(size);
        cx.update(|window, _| window.mouse_position())
    };
    assert_eq!(moved(&mut cx, 0., 0.), at(50., 60.), "the window as it was");
    assert_eq!(moved(&mut cx, 20., 10.), at(30., 50.), "moved");
    assert_eq!(moved(&mut cx, 100., 0.), at(-70., 50.), "moved off it");

    // The mouse says where it is itself, too.
    cx.simulate_mouse_move(at(5., 6.), None, Modifiers::default());
    assert_eq!(moved(&mut cx, 0., 0.), at(5., 6.));
}
