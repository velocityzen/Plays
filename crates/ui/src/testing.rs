//! Helpers for tests that use a window like a person does.
//!
//! The functions find an element by its `debug_selector`, click it, press
//! keys, and move through the controls with Tab. Use them in a
//! `#[gpui::test]`. The test platform of gpui does not produce pixels, so
//! tests check what happens and where elements are.
//!
//! A function that takes the selector of an element panics if the window does
//! not show that element, unless its description says otherwise. The module is
//! available in the tests of this crate, and in other crates with the feature
//! `testing`.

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

/// Prepares the user interface for a test of this crate alone.
///
/// It sets the font, the system colors and the key bindings of the text field
/// and the name sheet. It also turns fades off.
pub fn set_up(cx: &mut App) {
    cx.set_global(UiFont(pick_ui_font(cx)));
    refresh_system_colors(cx);
    text_input::bind_keys(cx);
    name_sheet::bind_keys(cx);
    Fades::NONE.set(cx);
}

/// Draws the window again with its current state.
///
/// Use it after a change that does not redraw the window by itself.
pub fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
}

/// A fade duration that is long enough to check the middle of a fade.
pub const SLOWLY: Duration = Duration::from_secs(60);
/// A short fade duration. [`finish_quick_fades`] completes a fade of this
/// duration.
pub const QUICKLY: Duration = Duration::from_millis(20);
/// A short time, in which a fade of the duration [`SLOWLY`] starts but does
/// not get far.
pub const A_MOMENT: Duration = Duration::from_millis(100);

/// Sets the duration of the fades of panels, menus and tooltips, in both
/// directions.
///
/// A fade that already runs keeps its duration.
pub fn fade_over(cx: &mut VisualTestContext, over: Duration) {
    cx.update(|_, cx| Fades::both(over).set(cx));
}

/// Moves the clock forward until fades of the duration [`QUICKLY`] are
/// complete, and draws the window.
pub fn finish_quick_fades(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(QUICKLY * 3);
    draw(cx);
}

/// Returns the opacity of the topmost panel at a point of the window, from 0
/// to 1.
///
/// Returns 0 if there is no panel at this point. The function does not find
/// panels with the Plain look.
pub fn opacity_at(cx: &mut VisualTestContext, at: Point<Pixels>) -> f32 {
    draw(cx);
    cx.update(|window, _| window.painted_backdrops())
        .into_iter()
        .rev()
        .find(|(bounds, _)| bounds.contains(&at))
        .map_or(0., |(_, style)| style.opacity)
}

/// Returns the bounds of the element with this selector.
///
/// # Panics
///
/// Panics if the window does not show the element.
pub fn find(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    draw(cx);
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("nothing on screen is tagged {selector:?}"))
}

/// Returns `true` if the window shows an element with this selector.
pub fn shows(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    draw(cx);
    cx.debug_bounds(selector).is_some()
}

/// Returns each line of text that the window shows, with its bounds.
///
/// Truncated text ends with "…", as on the screen.
pub fn painted(cx: &mut VisualTestContext) -> Vec<(SharedString, Bounds<Pixels>)> {
    draw(cx);
    cx.update(|window, _| window.painted_text())
}

/// Returns each icon that the window draws, with its path, its bounds and its
/// color.
///
/// The path has the form `icons/{name}.svg`. The list also contains icons
/// whose file does not exist, which are not visible.
pub fn icons(cx: &mut VisualTestContext) -> Vec<(SharedString, Bounds<Pixels>, Hsla)> {
    draw(cx);
    cx.update(|window, _| window.painted_svgs())
}

/// Rests the mouse on an element until its tooltip shows, and returns the
/// lines of the tooltip.
///
/// Returns an empty list if the element has no tooltip.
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

/// Checks that the tooltip of a button does not cover the menu that the button
/// opens.
///
/// The tooltip must not show while the menu is open, and must show again after
/// the menu closes.
///
/// - `button` is the selector of the button.
/// - `row` is the selector of a row in the menu.
/// - `says` has the lines of the tooltip.
/// - `open` opens the menu if its argument is `true`, and closes it otherwise.
///
/// # Panics
///
/// Panics if the tooltip or the menu does not behave as described.
pub fn assert_tooltip_hidden_over_menu(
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

/// Returns `true` if the menu row with this selector shows a check mark.
pub fn checked(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    let row = find(cx, selector);
    painted(cx).into_iter().any(|(text, bounds)| {
        let middle = bounds.center().y;
        text == "✓" && row.origin.y <= middle && middle <= row.bottom()
    })
}

/// Scrolls with the mouse wheel until the bottom of the element is inside the
/// window.
///
/// # Panics
///
/// Panics if the element is not inside the window after 50 steps.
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

/// Scrolls the content in the middle of the window back to its top.
pub fn scroll_to_top(cx: &mut VisualTestContext) {
    let size = cx.update(|window, _| window.viewport_size());
    cx.simulate_event(ScrollWheelEvent {
        position: point(size.width / 2.0, size.height / 2.0),
        delta: ScrollDelta::Pixels(point(px(0.0), size.height * 100.0)),
        ..ScrollWheelEvent::default()
    });
    cx.run_until_parked();
}

/// Moves the mouse to the center of an element.
pub fn hover(cx: &mut VisualTestContext, selector: &'static str) {
    let at = find(cx, selector).center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
}

/// Moves the mouse to the center of an element and clicks it.
pub fn click(cx: &mut VisualTestContext, selector: &'static str) {
    hover(cx, selector);
    let at = find(cx, selector).center();
    cx.simulate_click(at, Modifiers::none());
}

/// Moves the mouse to the center of an element and clicks it with the right
/// button.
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

/// Double-clicks the center of an element.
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

/// Drags the center of an element by a distance, in a few steps, and releases
/// the mouse button.
pub fn drag_by(cx: &mut VisualTestContext, selector: &'static str, by: Point<Pixels>) {
    let from = find(cx, selector).center();
    drag_from(cx, from, by);
}

/// Drags from a point of the window by a distance, in a few steps, and
/// releases the mouse button.
pub fn drag_from(cx: &mut VisualTestContext, from: Point<Pixels>, by: Point<Pixels>) {
    let at = hold_from(cx, from, by);
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
}

/// Drags like [`drag_from`], but keeps the mouse button pressed.
///
/// Returns the final position of the mouse. Release the button there.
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

/// Drags the center of the element `from` to the center of the element `to`.
pub fn drag(cx: &mut VisualTestContext, from: &'static str, to: &'static str) {
    let by = find(cx, to).center() - find(cx, from).center();
    drag_by(cx, from, by);
}

/// Presses and releases keys, one after another.
///
/// `keys` has the names that gpui uses, separated by spaces. For example,
/// "secondary-w" is ⌘W on macOS and Ctrl+W on other systems, and "m space" is
/// M and then Space.
///
/// # Panics
///
/// Panics if gpui does not know a key.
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
            .capture_any_mouse_down(|_, window, cx| focus::hide_ring(window, cx))
            .child(self.view.clone())
    }
}

/// Prepares the user interface with [`set_up`] and opens a window like
/// [`tabbed`].
pub fn open_tabbed<V: Render>(
    cx: &mut TestAppContext,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> (Entity<V>, &mut VisualTestContext) {
    cx.update(set_up);
    tabbed(cx, build)
}

/// Opens a window with keyboard navigation for the view that `build` creates.
///
/// The window is active and has the keyboard focus. The caller must prepare
/// the app first, for example with [`set_up`].
///
/// # Panics
///
/// Panics if gpui does not create the view.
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

/// Returns the selector of the element that has the focus ring around it.
///
/// Returns `None` if there is no ring, or if it is around none of the
/// `selectors`. The window does not need to show all of them.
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

/// Presses Tab until the element has the focus ring.
///
/// # Panics
///
/// Panics if the element does not have the ring after 100 presses.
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

/// Returns the selector of the menu row that is highlighted for the keyboard.
///
/// Returns `None` if no row is highlighted, or if it is none of the `rows`.
/// The window does not need to show all of them.
pub fn lit(cx: &mut VisualTestContext, rows: &[&'static str]) -> Option<&'static str> {
    if !shows(cx, "lit") {
        return None;
    }
    let lit = find(cx, "lit").center();
    rows.iter()
        .copied()
        .find(|&row| shows(cx, row) && find(cx, row).contains(&lit))
}

/// All resize handles of a window frame, in the order of the frame: first the
/// sides, then the corners.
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

/// Makes the app draw the window decorations from now on. `tiling` says which
/// sides are tiled.
pub fn decorated(cx: &mut VisualTestContext, tiling: Tiling) {
    cx.simulate_decorations(Decorations::Client { tiling });
    cx.run_until_parked();
}

/// Returns the resize handles that the window frame shows, in the order of
/// [`HANDLES`].
pub fn handles_shown(cx: &mut VisualTestContext) -> Vec<ResizeEdge> {
    HANDLES
        .into_iter()
        .filter(|edge| shows(cx, frame::handle_selector(*edge)))
        .collect()
}

/// Checks that the window buttons are at their standard position.
///
/// It first makes the app draw the window decorations.
///
/// - `top` is the selector of the bar at the top of the window, which must end
///   one gap before the buttons.
/// - `first` is the selector of the first button.
///
/// # Panics
///
/// Panics if a button is at another position.
pub fn assert_buttons_in_place(cx: &mut VisualTestContext, top: &'static str, first: &'static str) {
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
