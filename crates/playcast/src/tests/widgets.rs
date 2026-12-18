use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Keystroke, Modifiers, MouseButton, TestAppContext, point};

use super::*;

/// A key held with a command types nothing, though it has the key's
/// character, as Linux gives it with Super; a key alone types it.
#[gpui::test]
fn a_key_with_a_command_types_nothing(cx: &mut TestAppContext) {
    let window = cx.add_window(|window, cx| TextField::new("ab", "", false, window, cx));
    window
        .update(cx, |field, window, cx| {
            window.focus(&field.focus_handle(cx));
            window.refresh();
        })
        .unwrap();
    cx.run_until_parked();
    let key = |modifiers: Modifiers| Keystroke {
        modifiers,
        key: "v".into(),
        key_char: Some("v".into()),
    };
    for modifiers in [
        Modifiers {
            platform: true,
            ..Modifiers::none()
        },
        Modifiers::control(),
        Modifiers {
            function: true,
            ..Modifiers::none()
        },
    ] {
        cx.dispatch_keystroke(window.into(), key(modifiers));
    }
    let text = |cx: &mut TestAppContext| {
        window
            .update(cx, |field, _, _| field.text().to_owned())
            .unwrap()
    };
    assert_eq!(text(cx), "ab");
    cx.dispatch_keystroke(window.into(), key(Modifiers::none()));
    assert_eq!(text(cx), "abv");
}

/// Pressed, the slider goes where it's pressed; dragged, where the mouse
/// is, though it's past its ends; let go, it says it's done. The mouse
/// moved or let go elsewhere slides nothing.
#[gpui::test]
fn the_slider_goes_where_it_is_pressed_and_dragged(cx: &mut TestAppContext) {
    let (slider, cx) = cx.add_window_view(|_, _| Slider::new(0.5));
    let slid = Rc::new(RefCell::new(Vec::new()));
    let hearing = Rc::clone(&slid);
    cx.update(|_, cx| {
        cx.subscribe(&slider, move |_, Slid { share, done }: &Slid, _| {
            hearing.borrow_mut().push(((share * 100.0).round(), *done));
        })
        .detach();
    });
    cx.run_until_parked();
    let bounds = cx.debug_bounds("slider").expect("the slider");
    let at = |share: f32| {
        point(
            bounds.origin.x + bounds.size.width * share,
            bounds.origin.y + bounds.size.height / 2.,
        )
    };
    let below = point(bounds.origin.x, bounds.origin.y + bounds.size.height * 3.);
    let none = Modifiers::none();
    cx.simulate_mouse_move(at(0.1), MouseButton::Left, none);
    cx.simulate_mouse_up(at(0.1), MouseButton::Left, none);
    cx.simulate_mouse_down(below, MouseButton::Left, none);
    cx.simulate_mouse_move(at(0.1), MouseButton::Left, none);
    cx.simulate_mouse_up(below, MouseButton::Left, none);
    assert_eq!(*slid.borrow(), [], "nothing pressed in it");
    cx.simulate_mouse_down(at(0.25), MouseButton::Right, none);
    cx.simulate_mouse_up(at(0.25), MouseButton::Right, none);
    assert_eq!(*slid.borrow(), [], "but by the left button");

    cx.simulate_mouse_down(at(0.25), MouseButton::Left, none);
    cx.simulate_mouse_move(at(0.75), MouseButton::Left, none);
    cx.simulate_mouse_move(at(0.6), None, none);
    cx.simulate_mouse_move(
        point(bounds.origin.x - px(50.), below.y),
        MouseButton::Left,
        none,
    );
    cx.simulate_mouse_up(at(1.5), MouseButton::Left, none);
    cx.simulate_mouse_move(at(0.3), MouseButton::Left, none);
    assert_eq!(
        *slid.borrow(),
        [(25.0, false), (75.0, false), (0.0, false), (100.0, true)]
    );
    assert_eq!(slider.read_with(cx, |slider, _| slider.share), 1.0);
}
