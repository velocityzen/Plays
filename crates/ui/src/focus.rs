//! Keyboard navigation through the controls of a window.
//!
//! A window opts in with [`navigate`]. Its controls are then tab stops: Tab
//! and Shift+Tab move the focus from one control to the next. Space or Return
//! clicks the focused control, and some controls also use the arrow keys.
//!
//! The focused control shows a ring after a key moved the focus, until the
//! user presses a mouse button, as on macOS. The window must handle these
//! events:
//!
//! 1. Call [`tab`] when the user presses Tab or Shift+Tab.
//! 2. Call [`hide_ring`] when the user presses a mouse button.
//! 3. Call [`forget`] when the window is closed.
//!
//! The components of this crate become tab stops by themselves. For another
//! control, use [`tab_stop`], or [`tab_stop_handle`] with [`KeyFocus`]. A
//! scrollable list can scroll the focused control into view with
//! [`reveal_from`] and
//! [`reveal_in`].

use std::collections::HashMap;

use gpui::prelude::FluentBuilder;
use gpui::prelude::*;
use gpui::{
    App, Bounds, Component, ElementId, FocusHandle, Global, Pixels, ScrollHandle, Window, WindowId,
    canvas, div,
};

use crate::theme::Theme;
use crate::theme::controls::{FOCUS_RING, FOCUS_RING_OPACITY, REVEAL_MARGIN};

/// What keys did last in a window Tab goes through.
#[derive(Default)]
struct Keys {
    /// Whether the control focused shows its ring: keys moved to it.
    ring: bool,
    /// Whether the control focused is still to scroll into view.
    reveal: bool,
    /// Where the control focused was drawn, as far as this frame got.
    drawn: Option<Bounds<Pixels>>,
}

/// The windows Tab goes through, by their id.
#[derive(Default)]
struct Navigable(HashMap<WindowId, Keys>);
impl Global for Navigable {}

fn window_id(window: &Window) -> WindowId {
    window.window_handle().window_id()
}

fn keys<'a>(window: &Window, cx: &'a App) -> Option<&'a Keys> {
    cx.try_global::<Navigable>()?.0.get(&window_id(window))
}

fn keys_mut<'a>(window: &Window, cx: &'a mut App) -> Option<&'a mut Keys> {
    let id = window_id(window);
    if !cx.has_global::<Navigable>() {
        return None;
    }
    cx.global_mut::<Navigable>().0.get_mut(&id)
}

/// Turns on keyboard navigation in a window, until [`forget`].
pub fn navigate(window: &Window, cx: &mut App) {
    let id = window_id(window);
    cx.default_global::<Navigable>()
        .0
        .insert(id, Keys::default());
}

/// Removes the state of a window that is closed.
pub fn forget(id: WindowId, cx: &mut App) {
    if cx.has_global::<Navigable>() {
        cx.global_mut::<Navigable>().0.remove(&id);
    }
}

/// Returns `true` if the window has keyboard navigation.
pub fn navigable(window: &Window, cx: &App) -> bool {
    keys(window, cx).is_some()
}

/// Moves the focus to the next control, or to the previous one if `forward` is
/// `false`.
///
/// After the last control comes the first one.
pub fn tab(forward: bool, window: &mut Window, cx: &mut App) {
    if forward {
        window.focus_next();
    } else {
        window.focus_prev();
    }
    show_ring(window, cx);
}

/// Reports that a key moved the focus.
///
/// The focused control then shows its ring and scrolls into view. [`tab`] and
/// [`step_within`] call this. Call it yourself if you move the focus in
/// another way.
pub fn show_ring(window: &mut Window, cx: &mut App) {
    if let Some(keys) = keys_mut(window, cx) {
        keys.ring = true;
        keys.reveal = true;
        window.refresh();
    }
}

/// Moves the focus to the next tab stop inside an element, or to the previous
/// one if `forward` is `false`.
///
/// Use it for the arrow keys in a menu. After the last tab stop comes the
/// first one. If the focus is outside `within`, it moves to the first or the
/// last tab stop inside. If there is no tab stop inside, the focus does not
/// change.
pub fn step_within(within: &FocusHandle, forward: bool, window: &mut Window, cx: &mut App) {
    let Some(from) = window.focused(cx) else {
        return;
    };
    let mut first = None;
    loop {
        if forward {
            window.focus_next();
        } else {
            window.focus_prev();
        }
        let Some(at) = window.focused(cx) else {
            break;
        };
        if within.contains(&at, window) {
            show_ring(window, cx);
            return;
        }
        // Round every tab stop, or back where it started.
        if at == from || first.as_ref() == Some(&at) {
            break;
        }
        first.get_or_insert(at);
    }
    window.focus(&from);
}

/// Reports that the user pressed a mouse button. The ring disappears until a
/// key moves the focus again.
pub fn hide_ring(window: &mut Window, cx: &mut App) {
    if let Some(keys) = keys_mut(window, cx)
        && (keys.ring || keys.reveal)
    {
        keys.ring = false;
        keys.reveal = false;
        window.refresh();
    }
}

/// Returns the focus handle that makes a control a tab stop.
///
/// Returns `None` if the window has no keyboard navigation. `id` identifies
/// the control, and the handle exists as long as the control is drawn in each
/// frame. Pass the handle to [`KeyFocus::key_focus`].
pub fn tab_stop_handle(
    id: impl Into<ElementId>,
    window: &mut Window,
    cx: &mut App,
) -> Option<FocusHandle> {
    if !navigable(window, cx) {
        return None;
    }
    let stop = window.use_keyed_state(id, cx, |_, cx| cx.focus_handle().tab_stop(true));
    Some(stop.read(cx).clone())
}

/// Returns `true` if the control shows the ring: it has the focus, and a key
/// moved the focus to it.
pub fn shows_ring(stop: &FocusHandle, window: &Window, cx: &App) -> bool {
    stop.is_focused(window) && keys(window, cx).is_some_and(|keys| keys.ring)
}

/// Adds keyboard focus to an element.
pub trait KeyFocus: InteractiveElement + ParentElement + FluentBuilder + Sized {
    /// Makes the element take the focus of `stop`.
    ///
    /// While it has the focus, the element records its position, so that a
    /// list can scroll it into view. `corner` is the corner radius of the
    /// control, for the ring around it. `None` draws no ring. If `stop` is
    /// `None`, the element does not change.
    fn key_focus(
        self,
        stop: Option<&FocusHandle>,
        corner: Option<Pixels>,
        window: &Window,
        cx: &App,
    ) -> Self {
        let Some(stop) = stop else {
            return self;
        };
        let focused = stop.is_focused(window);
        let corner = corner.filter(|_| shows_ring(stop, window, cx));
        self.track_focus(stop)
            .when(focused, |this| this.child(tracked()))
            .when_some(corner, |this, corner| this.child(ring(corner, window, cx)))
    }
}

impl<E: InteractiveElement + ParentElement + FluentBuilder> KeyFocus for E {}

/// Returns the ring around a focused control.
///
/// Add it as a child of the control. It is drawn outside the bounds of the
/// control. `corner` is the corner radius of the control.
pub fn ring(corner: Pixels, window: &Window, cx: &App) -> impl IntoElement {
    div()
        .debug_selector(|| "focus-ring".into())
        .absolute()
        .top(-FOCUS_RING)
        .left(-FOCUS_RING)
        .right(-FOCUS_RING)
        .bottom(-FOCUS_RING)
        .border(FOCUS_RING)
        .border_color(Theme::get(window, cx).accent.opacity(FOCUS_RING_OPACITY))
        .superellipse(corner + FOCUS_RING)
}

/// Makes a control a tab stop, if the window has keyboard navigation.
///
/// Use this function where you have no access to the window. Otherwise,
/// [`tab_stop_handle`] and [`KeyFocus::key_focus`] do the same. `corner` is the
/// corner radius of the control, and `None` draws no ring.
pub fn tab_stop<E>(id: impl Into<ElementId>, corner: Option<Pixels>, control: E) -> Stop<E>
where
    E: InteractiveElement + ParentElement + FluentBuilder + IntoElement + 'static,
{
    Stop {
        id: id.into(),
        corner,
        control,
    }
}

/// A control that [`tab_stop`] made a tab stop.
pub struct Stop<E> {
    id: ElementId,
    corner: Option<Pixels>,
    control: E,
}

impl<E> RenderOnce for Stop<E>
where
    E: InteractiveElement + ParentElement + FluentBuilder + IntoElement + 'static,
{
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let stop = tab_stop_handle(self.id, window, cx);
        self.control
            .key_focus(stop.as_ref(), self.corner, window, cx)
    }
}

impl<E> IntoElement for Stop<E>
where
    E: InteractiveElement + ParentElement + FluentBuilder + IntoElement + 'static,
{
    type Element = Component<Self>;

    fn into_element(self) -> Self::Element {
        Component::new(self)
    }
}

/// Notes where the control it's in is drawn: over all of it, taking no
/// room.
fn tracked() -> impl IntoElement {
    canvas(
        |bounds, window, cx| {
            if let Some(keys) = keys_mut(window, cx) {
                keys.drawn = Some(bounds);
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .inset_0()
}

/// Returns the element that must be the first child of a list that scrolls to
/// the focused control.
///
/// It marks the start of the list, so that the list ignores controls outside
/// it. The last child must be [`reveal_in`].
pub fn reveal_from() -> impl IntoElement {
    canvas(
        |_, window, cx| {
            if let Some(keys) = keys_mut(window, cx) {
                keys.drawn = None;
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
}

/// Returns the element that must be the last child of a list that scrolls to
/// the focused control.
///
/// If a key moved the focus to a control in the list, the list scrolls until
/// the control is visible, with a small margin. `scroll` is the scroll handle
/// of the list. The first child of the list must be [`reveal_from`].
pub fn reveal_in(scroll: &ScrollHandle) -> impl IntoElement {
    let scroll = scroll.clone();
    canvas(
        move |_, window, cx| {
            let Some(keys) = keys_mut(window, cx) else {
                return;
            };
            let Some(drawn) = keys.drawn.filter(|_| keys.reveal) else {
                return;
            };
            keys.reveal = false;
            let view = scroll.bounds();
            let mut offset = scroll.offset();
            let (top, bottom) = (drawn.top() - REVEAL_MARGIN, drawn.bottom() + REVEAL_MARGIN);
            if top < view.top() {
                offset.y += view.top() - top;
            } else if bottom > view.bottom() {
                offset.y -= bottom - view.bottom();
            } else {
                return;
            }
            let furthest = -scroll.max_offset().height;
            offset.y = offset.y.clamp(furthest.min(Pixels::ZERO), Pixels::ZERO);
            scroll.set_offset(offset);
            window.refresh();
        },
        |_, _, _, _| {},
    )
    .absolute()
}

#[cfg(test)]
#[path = "tests/focus.rs"]
mod tests;
