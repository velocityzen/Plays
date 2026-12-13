use super::*;
use crate::{
    ScrollDelta, ScrollWheelEvent, TestAppContext, TouchPhase, VisualTestContext, div, point, px,
};

/// How long a 120 Hz display's refresh lasts.
const REFRESH: Duration = Duration::from_micros(8_333);

/// A window that draws nothing that changes.
struct Still;

impl Render for Still {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

/// A window of its own, opened and standing still, active or with another
/// window active.
fn standing_still(active: bool, cx: &mut TestAppContext) -> VisualTestContext {
    let window = cx.add_window(|_, _| Still);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    if active {
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
    } else {
        cx.deactivate_window();
    }
    assert_eq!(cx.update(|window, _| window.is_window_active()), active);
    assert!(steps_till_idle(&mut cx, 500).is_some(), "never stood still");
    cx
}

/// The window stepped as a 120 Hz display refreshes, the clock moving
/// with it, till a step leaves it idle: how many steps that took, if no
/// more than `most`.
fn steps_till_idle(cx: &mut VisualTestContext, most: u32) -> Option<u32> {
    (1..=most).find(|_| {
        cx.executor().advance_clock(REFRESH);
        cx.simulate_step()
    })
}

/// That `steps` refreshes after input is the first a second after it.
fn a_second_after(steps: u32) {
    assert!(
        REFRESH * (steps - 1) < PRESENT_AFTER_INPUT && REFRESH * steps >= PRESENT_AFTER_INPUT,
        "stood still {steps} refreshes after input, not the first a second after"
    );
}

/// The wheel turned over it, as a trackpad does, changing nothing.
fn wheel(cx: &mut VisualTestContext) {
    cx.simulate_event(ScrollWheelEvent {
        position: point(px(10.), px(10.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-3.))),
        modifiers: Default::default(),
        touch_phase: TouchPhase::Moved,
    });
}

#[crate::test]
fn a_window_steps_for_a_second_after_input_with_another_window_active(cx: &mut TestAppContext) {
    let mut cx = standing_still(false, cx);
    let (_, woken) = cx.idling();
    wheel(&mut cx);
    assert_eq!(cx.idling(), (false, woken + 1), "not woken by input");
    a_second_after(steps_till_idle(&mut cx, 500).expect("never stood still again"));

    // A second gone, time passing doesn't wake it.
    cx.executor().advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert_eq!(cx.idling(), (true, woken + 1), "woken with nothing new");
}

#[crate::test]
fn an_active_window_steps_for_a_second_after_input_too(cx: &mut TestAppContext) {
    let mut cx = standing_still(true, cx);
    wheel(&mut cx);
    a_second_after(steps_till_idle(&mut cx, 500).expect("never stood still again"));
}

#[crate::test]
fn a_window_given_no_input_stands_still_with_another_window_active(cx: &mut TestAppContext) {
    let mut cx = standing_still(false, cx);
    assert_eq!(
        steps_till_idle(&mut cx, 1),
        Some(1),
        "stepped on with nothing to do"
    );
}
