//! Going through a window's controls by keyboard, in a window that lets
//! it, as Settings does: Tab and ⇧Tab go from control to control, each a
//! tab stop of its own (`stop`), and the one focused shows a ring from
//! then till the mouse is pressed, as on macOS. Space or Return presses
//! the control focused (gpui clicks it), and some take arrows too. Gone to
//! by keys, a control out of view scrolls into it, in a list that says so
//! (`reveal_from`, `reveal_in`).

use std::collections::HashMap;

use gpui::prelude::FluentBuilder;
use gpui::prelude::*;
use gpui::{
    App, Bounds, Component, ElementId, FocusHandle, Global, Pixels, ScrollHandle, Window, WindowId,
    canvas, div,
};

use crate::ui::theme::Theme;
use crate::ui::theme::controls::{FOCUS_RING, FOCUS_RING_OPACITY, REVEAL_MARGIN};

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

/// Let Tab go through `window`'s controls, till `forget`.
pub fn navigate(window: &Window, cx: &mut App) {
    let id = window_id(window);
    cx.default_global::<Navigable>()
        .0
        .insert(id, Keys::default());
}

/// The window `id` is gone.
pub fn forget(id: WindowId, cx: &mut App) {
    if cx.has_global::<Navigable>() {
        cx.global_mut::<Navigable>().0.remove(&id);
    }
}

/// Whether Tab goes through `window`'s controls.
pub fn navigable(window: &Window, cx: &App) -> bool {
    keys(window, cx).is_some()
}

/// Tab, or ⇧Tab: the next control, or the one before, the last after
/// the first.
pub fn tab(forward: bool, window: &mut Window, cx: &mut App) {
    if forward {
        window.focus_next();
    } else {
        window.focus_prev();
    }
    moved(window, cx);
}

/// Keys moved the focus: the control focused shows its ring, and scrolls
/// into view.
pub fn moved(window: &mut Window, cx: &mut App) {
    if let Some(keys) = keys_mut(window, cx) {
        keys.ring = true;
        keys.reveal = true;
        window.refresh();
    }
}

/// ↓ or ↑ in a menu, Tab or ⇧Tab too: the next tab stop in `within`, or
/// the one before, the last after the first; from outside it, its first
/// or last. Where there's none, the focus stays.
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
            moved(window, cx);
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

/// The mouse was pressed: no ring till keys move the focus again.
pub fn pressed(window: &mut Window, cx: &mut App) {
    if let Some(keys) = keys_mut(window, cx)
        && (keys.ring || keys.reveal)
    {
        keys.ring = false;
        keys.reveal = false;
        window.refresh();
    }
}

/// The focus of the control `id`, its tab stop, in a window Tab goes
/// through; it lasts as long as the control is drawn.
pub fn stop(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> Option<FocusHandle> {
    if !navigable(window, cx) {
        return None;
    }
    let stop = window.use_keyed_state(id, cx, |_, cx| cx.focus_handle().tab_stop(true));
    Some(stop.read(cx).clone())
}

/// Whether `stop` shows its ring: it's focused, by keys.
pub fn ringed(stop: &FocusHandle, window: &Window, cx: &App) -> bool {
    stop.is_focused(window) && keys(window, cx).is_some_and(|keys| keys.ring)
}

/// Focused by keys, through `stop`, where there's one: where it's drawn,
/// for a list to scroll it into view, and with a ring round it, if
/// `corner`, the radius of its corners, says it has one.
pub trait KeyFocus: InteractiveElement + ParentElement + FluentBuilder + Sized {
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
        let corner = corner.filter(|_| ringed(stop, window, cx));
        self.track_focus(stop)
            .when(focused, |this| this.child(tracked()))
            .when_some(corner, |this, corner| this.child(ring(corner, window, cx)))
    }
}

impl<E: InteractiveElement + ParentElement + FluentBuilder> KeyFocus for E {}

/// The ring round a control keys moved to, whose corners are `corner`
/// round: outside it, over what's around.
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

/// `control`, a tab stop under the name `id` in a window Tab goes
/// through, ringed with corners `corner` round: for a control drawn where
/// the window isn't at hand.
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

/// A control made a tab stop by `tab_stop`.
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
        let stop = stop(self.id, window, cx);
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

/// The first child of a list that scrolls a control in it focused by keys
/// into view: what's drawn before isn't in it. `reveal_in` is the last.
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

/// The last child of a list `scroll` scrolls, after `reveal_from` and
/// what's in it: a control in it that keys moved to scrolls into view, as
/// much as it takes and a little more.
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
