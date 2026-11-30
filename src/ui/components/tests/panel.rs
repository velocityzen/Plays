//! What a scrollable panel too short for what's in it scrolls, and how
//! each look draws under it.

use gpui::prelude::*;
use gpui::{
    Context, Pixels, ScrollDelta, ScrollWheelEvent, TestAppContext, VisualTestContext, Window, div,
    point, px,
};

use super::Panel;
use crate::app;
use crate::ui::testing::find;

const ROWS: usize = 10;
const ROW: Pixels = px(30.);
/// The room inside each panel's top and bottom.
const PADDING: Pixels = px(8.);

/// Two panels side by side, drawn from one place, each `ROWS` rows and at
/// most `tall`, both scrollable or neither.
struct Panels {
    tall: Pixels,
    scrollable: bool,
}

impl Render for Panels {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .items_start()
            .gap_4()
            .p_4()
            .children(["left", "right"].map(|side| column(side, self.tall, self.scrollable)))
    }
}

/// `side`'s panel, its rows tagged `side-0` and on, reading "side 0" and
/// on.
fn column(side: &'static str, tall: Pixels, scrollable: bool) -> Panel {
    Panel::new()
        .id(side)
        .w(px(120.))
        .max_h(tall)
        .py(PADDING)
        .when(scrollable, Panel::scrollable)
        .children((0..ROWS).map(|at| {
            div()
                .debug_selector(move || format!("{side}-{at}"))
                .h(ROW)
                .child(format!("{side} {at}"))
        }))
}

/// A window of two scrollable panels at most `tall`.
fn open(cx: &mut TestAppContext, tall: Pixels) -> &mut VisualTestContext {
    open_with(cx, tall, true)
}

fn open_with(cx: &mut TestAppContext, tall: Pixels, scrollable: bool) -> &mut VisualTestContext {
    cx.update(app::set_up_for_tests);
    let (_, cx) = cx.add_window_view(move |_, _| Panels { tall, scrollable });
    cx.run_until_parked();
    cx
}

/// Turn the wheel over the middle of the element tagged `over`, `times`
/// times, as if to see further down.
fn wheel(cx: &mut VisualTestContext, over: &'static str, times: usize) {
    for _ in 0..times {
        let position = find(cx, over).center();
        cx.simulate_event(ScrollWheelEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
            ..ScrollWheelEvent::default()
        });
        cx.run_until_parked();
    }
}

#[gpui::test]
fn a_scrollable_panel_too_short_for_whats_in_it_scrolls_to_the_rest(cx: &mut TestAppContext) {
    let cx = open(cx, px(100.));
    let panel = find(cx, "left");
    assert_eq!(panel.size.height, px(100.), "no taller than it may be");
    assert!(
        find(cx, "left-9").top() > panel.bottom(),
        "its last row out of sight"
    );
    wheel(cx, "left", 20);
    assert_eq!(find(cx, "left"), panel, "the panel itself stays put");
    let (first, last) = (find(cx, "left-0"), find(cx, "left-9"));
    assert!(
        panel.top() + PADDING <= last.top() && last.bottom() <= panel.bottom() - PADDING,
        "its last row in sight, inside its padding: {last:?} in {panel:?}"
    );
    assert!(first.bottom() < panel.top(), "its first gone up: {first:?}");
}

#[gpui::test]
fn a_scrollable_panel_shows_what_scrolls_only_inside_its_padding(cx: &mut TestAppContext) {
    let cx = open(cx, px(100.));
    wheel(cx, "left", 1);
    let panel = find(cx, "left");
    let clips: Vec<_> = cx
        .update(|window, _| window.painted_text_clips())
        .into_iter()
        .filter(|(text, _)| text.starts_with("left"))
        .collect();
    assert!(!clips.is_empty(), "its rows are drawn");
    for (text, clip) in clips {
        assert!(
            panel.top() + PADDING <= clip.top() && clip.bottom() <= panel.bottom() - PADDING,
            "{text:?} clipped to {clip:?}, inside {panel:?}'s padding"
        );
    }
}

#[gpui::test]
fn panels_drawn_from_one_place_scroll_on_their_own(cx: &mut TestAppContext) {
    let cx = open(cx, px(100.));
    let right = find(cx, "right-0");
    wheel(cx, "left", 3);
    assert!(
        find(cx, "left-0").top() < right.top(),
        "the left one scrolls"
    );
    assert_eq!(find(cx, "right-0"), right, "the right one doesn't");
}

#[gpui::test]
fn a_panel_not_made_scrollable_keeps_what_doesnt_fit_out_of_sight(cx: &mut TestAppContext) {
    let cx = open_with(cx, px(100.), false);
    let (panel, first) = (find(cx, "left"), find(cx, "left-0"));
    assert_eq!(panel.size.height, px(100.), "no taller than it may be");
    wheel(cx, "left", 20);
    assert_eq!(find(cx, "left-0"), first, "nothing in it moves");
    assert!(
        find(cx, "left-9").top() > panel.bottom(),
        "its last row still out of sight"
    );
}

#[gpui::test]
fn a_scrollable_panel_with_room_for_whats_in_it_stays_put(cx: &mut TestAppContext) {
    let cx = open(cx, px(400.));
    let (panel, first) = (find(cx, "left"), find(cx, "left-0"));
    assert!(panel.size.height < px(400.), "as tall as its rows");
    wheel(cx, "left", 3);
    assert_eq!(find(cx, "left-0"), first);
}

/// How each look draws the picture under an overlay panel, drawn off
/// screen by the renderer windows use on macOS (Linux's has the same
/// shaders in WGSL).
#[cfg(target_os = "macos")]
#[path = "panel+macos.rs"]
mod looks;
