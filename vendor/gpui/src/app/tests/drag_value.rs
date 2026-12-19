//! Plays: what's dragged, as a `T`, in the app and in each window.

use super::*;
use crate::{
    AnyDrag, AppContext, Context, Empty, IntoElement, Point, Render, TestAppContext, WindowHandle,
    WindowId,
};
use std::sync::Arc;

/// Draws nothing.
struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// `value` dragged in the window `window`.
fn drag(value: u32, window: WindowId, cx: &mut App) {
    cx.active_drag = Some(AnyDrag {
        view: cx.new(|_| Blank).into(),
        value: Arc::new(value),
        cursor_offset: Point::default(),
        cursor_style: None,
        window,
    });
}

/// What `window` says is dragged in it, as a `u32` and as a `String`.
fn dragged_in(window: WindowHandle<Blank>, cx: &mut TestAppContext) -> (Option<u32>, bool) {
    window
        .update(cx, |_, window, cx| {
            let as_u32 = window.active_drag_value::<u32>(cx).copied();
            (as_u32, window.active_drag_value::<String>(cx).is_some())
        })
        .unwrap()
}

/// The app gives what's dragged as the `T` it is, and none as another, or
/// with nothing dragged.
#[crate::test]
fn the_app_gives_whats_dragged_as_the_t_it_is(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Blank);
    cx.update(|cx| {
        assert_eq!(cx.active_drag_value::<u32>(), None);
        drag(7, window.window_id(), cx);
        assert_eq!(cx.active_drag_value::<u32>(), Some(&7));
        assert_eq!(cx.active_drag_value::<String>(), None);
    });
}

/// A window gives what's dragged in it as the `T` it is, and none as
/// another. Another window gives none, as does each with nothing dragged.
#[crate::test]
fn a_window_gives_only_whats_dragged_in_it(cx: &mut TestAppContext) {
    let dragged_in_it = cx.add_window(|_, _| Blank);
    let another = cx.add_window(|_, _| Blank);
    assert_eq!(dragged_in(dragged_in_it, cx), (None, false));
    cx.update(|cx| drag(7, dragged_in_it.window_id(), cx));
    assert_eq!(dragged_in(dragged_in_it, cx), (Some(7), false));
    assert_eq!(dragged_in(another, cx), (None, false));
    cx.update(|cx| drag(8, another.window_id(), cx));
    assert_eq!(dragged_in(dragged_in_it, cx), (None, false));
    assert_eq!(dragged_in(another, cx), (Some(8), false));
}
