use super::*;
use crate::{
    AnyView, ScrollDelta, ScrollWheelEvent, StyleRefinement, TestAppContext, VisualTestContext,
    deferred, div, point, px, red, svg,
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
        ..ScrollWheelEvent::default()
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

/// A line of text, an SVG and what's drawn after the rest, each tagged but
/// the text, and how many times it was asked for them.
struct Kept {
    renders: usize,
}

impl Render for Kept {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        self.renders += 1;
        let icon = svg().path("kept.svg").size(px(10.)).text_color(red());
        let late = div().debug_selector(|| "late".into()).size(px(5.));
        div()
            .debug_selector(|| "kept".into())
            .size_full()
            .child("Kept")
            .child(icon.debug_selector(|| "icon".into()))
            .child(deferred(late))
    }
}

/// Lines of text under a cached view, while that's `shown`.
struct Around {
    lines: usize,
    kept: Entity<Kept>,
    shown: bool,
}

impl Render for Around {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let whole = StyleRefinement::default().absolute().top_0().left_0();
        let kept = AnyView::from(self.kept.clone()).cached(whole.size_full());
        div()
            .size_full()
            .children((0..self.lines).map(|_| "Around"))
            .children(self.shown.then_some(kept))
    }
}

/// A cached view the window draws again as it was, though it isn't asked
/// for its elements, is still there for tests to read, frame after frame,
/// wherever in the frame it comes; and gone once the window leaves it out.
#[crate::test]
fn a_view_drawn_again_from_the_last_frame_is_still_there_for_tests(cx: &mut TestAppContext) {
    let (around, cx) = cx.add_window_view(|_, cx| Around {
        lines: 1,
        kept: cx.new(|_| Kept { renders: 0 }),
        shown: true,
    });
    cx.run_until_parked();
    let kept = around.read_with(cx, |around, _| around.kept.clone());
    let read = |cx: &mut VisualTestContext| {
        let tagged = ["kept", "icon", "late"].map(|tag| cx.debug_bounds(tag));
        let (mut text, svgs) =
            cx.update(|window, _| (window.painted_text(), window.painted_svgs()));
        text.retain(|(text, _)| text == "Kept");
        (tagged, text, svgs)
    };
    let first = read(cx);
    assert!(first.0.iter().all(Option::is_some), "{first:?}");
    assert_eq!((first.1.len(), first.2.len()), (1, 1), "{first:?}");
    let renders = kept.read_with(cx, |kept, _| kept.renders);

    for lines in [3, 2, 2] {
        around.update(cx, |around, cx| {
            around.lines = lines;
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(read(cx), first, "{lines} lines around it");
        assert_eq!(kept.read_with(cx, |kept, _| kept.renders), renders);
    }

    around.update(cx, |around, cx| {
        around.shown = false;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(read(cx), ([None; 3], Vec::new(), Vec::new()));
}
