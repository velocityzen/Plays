//! Driving windows in `#[gpui::test]`s, as someone at the screen would:
//! find what's shown by its `debug_selector`, click it, press keys, and
//! Tab through a window's controls. gpui's test platform draws nothing,
//! so tests check what happens and where things are, not pixels. For this
//! crate's tests, and other crates' with its `testing` feature.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnyView, App, Bounds, Context, Decorations, Entity, FocusHandle, Hsla, KeyDownEvent,
    KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels, Point,
    ResizeEdge, ScrollDelta, ScrollWheelEvent, SharedString, TestAppContext, Tiling,
    VisualTestContext, Window, div, point, px,
};

use crate::components::name_sheet;
use crate::fade::Fades;
use crate::focus;
use crate::frame;
use crate::text_input;
use crate::theme::frame::{BUTTONS_END, BUTTONS_GAP};
use crate::theme::layout::TOOLBAR_HEIGHT;
use crate::theme::{UiFont, pick_ui_font, refresh_system_colors};

/// The UI as an app sets it up, for a test of it alone: its font, the
/// system's colors, and its keys, with fades at once, as in the app's
/// tests.
pub fn set_up(cx: &mut App) {
    cx.set_global(UiFont(pick_ui_font(cx)));
    refresh_system_colors(cx);
    text_input::bind_keys(cx);
    name_sheet::bind_keys(cx);
    Fades::NONE.set(cx);
}

/// Draw the window as it is now: what a file says once it opens, say,
/// doesn't draw it again by itself.
pub fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

/// So long that a fade is still well on its way some while after it sets
/// off, and so short that it's done a moment later (`faded`).
pub const SLOWLY: Duration = Duration::from_secs(60);
pub const QUICKLY: Duration = Duration::from_millis(20);
/// A moment by the window's clock: what sets off `SLOWLY` gets a little of
/// the way in it.
pub const A_MOMENT: Duration = Duration::from_millis(100);

/// Fade the app's panels, menus and tooltips `over` that long each way,
/// from the next time each sets off.
pub fn fade_over(cx: &mut VisualTestContext, over: Duration) {
    cx.update(|_, cx| Fades::both(over).set(cx));
}

/// Fades set off `QUICKLY` done, as the window's clock moves on past them.
pub fn faded(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(QUICKLY * 3);
    draw(cx);
}

/// How far in what's drawn at `at` is: the opacity of the topmost backdrop
/// painted there (a Glass panel's), 0 where none is.
pub fn opacity_at(cx: &mut VisualTestContext, at: Point<Pixels>) -> f32 {
    draw(cx);
    cx.update(|window, _| window.painted_backdrops())
        .into_iter()
        .rev()
        .find(|(bounds, _)| bounds.contains(&at))
        .map_or(0., |(_, style)| style.opacity)
}

/// Where the element tagged `selector` is drawn.
pub fn find(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    draw(cx);
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("nothing on screen is tagged {selector:?}"))
}

/// Whether anything tagged `selector` is drawn.
pub fn shows(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    draw(cx);
    cx.debug_bounds(selector).is_some()
}

/// Each line of text drawn, as it reads (cut short with "…" where it
/// didn't fit), and where.
pub fn painted(cx: &mut VisualTestContext) -> Vec<(SharedString, Bounds<Pixels>)> {
    draw(cx);
    cx.update(|window, _| window.painted_text())
}

/// Each icon drawn, by its path, as `icons/{name}.svg`, where, and in what
/// color: one the app's assets don't have too, which shows nothing.
pub fn icons(cx: &mut VisualTestContext) -> Vec<(SharedString, Bounds<Pixels>, Hsla)> {
    draw(cx);
    cx.update(|window, _| window.painted_svgs())
}

/// What the tooltip of the element tagged `selector` says, a line each,
/// once the mouse has rested on it as long as gpui waits to show one;
/// nothing if it has none.
pub fn tooltip(cx: &mut VisualTestContext, selector: &'static str) -> Vec<String> {
    hover(cx, selector);
    cx.executor().advance_clock(Duration::from_millis(1100));
    cx.run_until_parked();
    let Some(tooltip) = shows(cx, "tooltip").then(|| find(cx, "tooltip")) else {
        return Vec::new();
    };
    painted(cx)
        .into_iter()
        .filter(|(_, at)| tooltip.contains(&at.center()))
        .map(|(text, _)| text.to_string())
        .collect()
}

/// That the button tagged `button` says `says` but not over the menu it
/// opens, which shows `row`, however the menu opens: clicked before its
/// tooltip shows, which then never does, nor as the mouse rests on it
/// under the menu; or opened by `open` (`false` closes it) while its
/// tooltip shows, which takes it away till the menu closes.
pub fn says_nothing_over_its_menu(
    cx: &mut VisualTestContext,
    button: &'static str,
    row: &'static str,
    says: &[&str],
    open: impl Fn(&mut VisualTestContext, bool),
) {
    let wait = |cx: &mut VisualTestContext, ms| {
        cx.executor().advance_clock(Duration::from_millis(ms));
        cx.run_until_parked();
    };
    hover(cx, button);
    wait(cx, 500);
    let at = find(cx, button).center();
    cx.simulate_click(at, Modifiers::none());
    assert!(shows(cx, row), "{button}'s menu opens");
    wait(cx, 1100);
    assert!(
        !shows(cx, "tooltip"),
        "{button}: not once it would have shown"
    );
    cx.simulate_mouse_move(at + point(px(2.), px(0.)), None, Modifiers::none());
    wait(cx, 1100);
    assert!(!shows(cx, "tooltip"), "{button}: nor as the mouse rests");

    open(cx, false);
    assert_eq!(tooltip(cx, button), says, "{button}: closed, it says");
    open(cx, true);
    assert!(shows(cx, row));
    assert!(!shows(cx, "tooltip"), "{button}: gone as its menu opens");
    open(cx, false);
    cx.simulate_mouse_move(at + point(px(2.), px(0.)), None, Modifiers::none());
    assert_eq!(tooltip(cx, button), says, "{button}: back once it closes");
}

/// Whether the menu row tagged `selector` is checked: drawn with a ✓.
pub fn checked(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    let row = find(cx, selector);
    painted(cx).into_iter().any(|(text, bounds)| {
        let middle = bounds.center().y;
        text == "✓" && row.origin.y <= middle && middle <= row.bottom()
    })
}

/// Scroll what's under the element tagged `selector` with the wheel, a
/// little at a time, until all of it is in the window.
pub fn scroll_to(cx: &mut VisualTestContext, selector: &'static str) {
    let height = cx.update(|window, _| window.viewport_size().height);
    for _ in 0..50 {
        let bounds = find(cx, selector);
        if bounds.bottom() <= height {
            return;
        }
        cx.simulate_event(ScrollWheelEvent {
            position: point(bounds.center().x, height / 2.0),
            delta: ScrollDelta::Pixels(point(px(0.0), px(-40.0))),
            ..ScrollWheelEvent::default()
        });
        cx.run_until_parked();
    }
    panic!("{selector:?} doesn't scroll into the window");
}

/// Scroll what's in the middle of the window back to its top.
pub fn scroll_to_top(cx: &mut VisualTestContext) {
    let size = cx.update(|window, _| window.viewport_size());
    cx.simulate_event(ScrollWheelEvent {
        position: point(size.width / 2.0, size.height / 2.0),
        delta: ScrollDelta::Pixels(point(px(0.0), size.height * 100.0)),
        ..ScrollWheelEvent::default()
    });
    cx.run_until_parked();
}

/// Move the mouse to the middle of the element tagged `selector`.
pub fn hover(cx: &mut VisualTestContext, selector: &'static str) {
    let at = find(cx, selector).center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
}

/// Click the middle of the element tagged `selector`, the mouse moving
/// there first, as it does.
pub fn click(cx: &mut VisualTestContext, selector: &'static str) {
    hover(cx, selector);
    let at = find(cx, selector).center();
    cx.simulate_click(at, Modifiers::none());
}

/// Right-click the middle of the element tagged `selector`, the mouse
/// moving there first, as it does.
pub fn right_click(cx: &mut VisualTestContext, selector: &'static str) {
    hover(cx, selector);
    let at = find(cx, selector).center();
    cx.simulate_event(MouseDownEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Right,
        click_count: 1,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Right,
        click_count: 1,
    });
}

/// Double-click the middle of the element tagged `selector`: a click, then
/// one the system counts as the second.
pub fn double_click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = find(cx, selector).center();
    cx.simulate_click(at, Modifiers::none());
    cx.simulate_event(MouseDownEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position: at,
        modifiers: Modifiers::none(),
        button: MouseButton::Left,
        click_count: 2,
    });
}

/// Press the middle of the element tagged `selector` and, with the
/// button down, move the mouse by `by`, a few steps at a time as a mouse
/// goes, and let go there.
pub fn drag_by(cx: &mut VisualTestContext, selector: &'static str, by: Point<Pixels>) {
    let from = find(cx, selector).center();
    drag_from(cx, from, by);
}

/// Press at `from`, the mouse moving there first, and, with the button
/// down, move the mouse by `by`, a few steps at a time as a mouse goes,
/// and let go there.
pub fn drag_from(cx: &mut VisualTestContext, from: Point<Pixels>, by: Point<Pixels>) {
    let at = hold_from(cx, from, by);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
}

/// As `drag_from`, but holding the button down at the end: where the
/// mouse is, to let go there.
pub fn hold_from(
    cx: &mut VisualTestContext,
    from: Point<Pixels>,
    by: Point<Pixels>,
) -> Point<Pixels> {
    const STEPS: u8 = 4;
    cx.simulate_mouse_move(from, None, Modifiers::none());
    cx.run_until_parked();
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    let mut at = from;
    for step in 1..=STEPS {
        let share = f32::from(step) / f32::from(STEPS);
        at = point(from.x + by.x * share, from.y + by.y * share);
        cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    }
    cx.run_until_parked();
    at
}

/// Drag the middle of the element tagged `from` to the middle of the one
/// tagged `to`.
pub fn drag(cx: &mut VisualTestContext, from: &'static str, to: &'static str) {
    let by = find(cx, to).center() - find(cx, from).center();
    drag_by(cx, from, by);
}

/// Press keys, as gpui writes them: "secondary-w" is ⌘W on macOS and
/// Ctrl+W elsewhere; "m", then "space", is "m space". Each is let go
/// before the next is pressed, as a keyboard does.
pub fn press(cx: &mut VisualTestContext, keys: &str) {
    let window = cx.update(|window, _| window.window_handle());
    for key in keys.split_whitespace() {
        cx.simulate_keystrokes(key);
        // Unless it closed the window.
        if cx.windows().contains(&window) {
            let keystroke = Keystroke::parse(key).expect("a key as gpui writes it");
            cx.simulate_event(KeyUpEvent { keystroke });
        }
    }
}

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

/// The UI set up for tests (`set_up`), with a window that Tab goes
/// through of the view `build` makes, in front, the keys on it.
pub fn open_tabbed<V: Render>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> (Entity<V>, &mut VisualTestContext) {
    cx.update(set_up);
    tabbed(cx, build)
}

/// A window that Tab goes through of the view `build` makes, in front,
/// the keys on it, in an app set up as its caller has it.
pub fn tabbed<V: Render>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> (Entity<V>, &mut VisualTestContext) {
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

/// Every handle, as the window's frame puts them: the sides, then the
/// corners over their ends.
pub const HANDLES: [ResizeEdge; 8] = [
    ResizeEdge::Top,
    ResizeEdge::Right,
    ResizeEdge::Bottom,
    ResizeEdge::Left,
    ResizeEdge::TopLeft,
    ResizeEdge::TopRight,
    ResizeEdge::BottomRight,
    ResizeEdge::BottomLeft,
];

/// The app draws the window's decorations from now on, its sides tiled so.
pub fn decorated(cx: &mut VisualTestContext, tiling: Tiling) {
    cx.simulate_decorations(Decorations::Client { tiling });
    cx.run_until_parked();
}

/// The handles of the window's frame shown, in `HANDLES`' order.
pub fn handles_shown(cx: &mut VisualTestContext) -> Vec<ResizeEdge> {
    HANDLES
        .into_iter()
        .filter(|edge| shows(cx, frame::name(*edge)))
        .collect()
}

/// That the window's buttons are where every window has them, the app
/// drawing its decorations: close as far from its right, halfway down a
/// toolbar, and the first of them, `first`, a gap after `top`, what runs
/// along the window's top.
pub fn buttons_in_place(cx: &mut VisualTestContext, top: &'static str, first: &'static str) {
    decorated(cx, Tiling::default());
    let inside = find(cx, "framed-window");
    let close = find(cx, "close-window");
    assert_eq!(inside.right() - close.right(), BUTTONS_END, "{top}");
    assert_eq!(
        close.center().y - inside.top(),
        TOOLBAR_HEIGHT / 2.,
        "{top}"
    );
    let ends = find(cx, top).right();
    assert_eq!(ends + BUTTONS_GAP, find(cx, first).left(), "{top}");
}
