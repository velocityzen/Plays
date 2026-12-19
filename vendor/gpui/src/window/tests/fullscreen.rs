//! Plays: how a window goes full screen, and on which display, and
//! where it is put, as the window says.

use super::*;
use crate::{
    Context, Empty, IntoElement, Render, TestAppContext, VisualTestContext, point, px, size,
};

/// Draws nothing.
struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// A window goes full screen in a Space of its own till it is told
/// otherwise, and then as it was last told.
#[crate::test]
fn a_window_goes_full_screen_as_it_was_last_told(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Blank);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.update(|window, _| {
        assert_eq!(window.fullscreen_style(), FullscreenStyle::OwnSpace);
        window.set_fullscreen_style(FullscreenStyle::OverDisplay);
        assert_eq!(window.fullscreen_style(), FullscreenStyle::OverDisplay);
        window.set_fullscreen_style(FullscreenStyle::OwnSpace);
        assert_eq!(window.fullscreen_style(), FullscreenStyle::OwnSpace);
    });
}

/// The display a window is on.
fn display_of(cx: &mut VisualTestContext) -> Option<DisplayId> {
    cx.update(|window, cx| window.display(cx).map(|display| display.id()))
}

/// A window going full screen on another display is full screen there,
/// once the update asking for it is done, as a system tells of the move.
#[crate::test]
fn a_window_goes_full_screen_on_the_display_asked(cx: &mut TestAppContext) {
    let second = cx.add_display(size(px(1920.), px(1080.)));
    let window = cx.add_window(|_, _| Blank);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    assert_ne!(display_of(&mut cx), Some(second));
    cx.update(|window, _| window.fullscreen_on(second));
    cx.run_until_parked();
    assert!(cx.update(|window, _| window.is_fullscreen()));
    assert_eq!(display_of(&mut cx), Some(second));
}

/// A window asked to go full screen on a display there isn't goes full
/// screen where it is.
#[crate::test]
fn a_window_asked_for_no_display_goes_full_screen_where_it_is(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Blank);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let first = display_of(&mut cx);
    assert!(first.is_some());
    cx.update(|window, _| window.fullscreen_on(DisplayId(9)));
    cx.run_until_parked();
    assert!(cx.update(|window, _| window.is_fullscreen()));
    assert_eq!(display_of(&mut cx), first);
}

/// A window moved and sized is where it was last asked to be.
#[crate::test]
fn a_window_moved_is_where_it_was_last_asked_to_be(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Blank);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    let there = Bounds::new(point(px(100.), px(50.)), size(px(640.), px(360.)));
    let then = Bounds::new(point(px(-300.), px(20.)), size(px(800.), px(450.)));
    cx.update(|window, _| window.set_frame(there));
    assert_eq!(cx.update(|window, _| window.bounds()), there);
    cx.update(|window, _| window.set_frame(then));
    assert_eq!(cx.update(|window, _| window.bounds()), then);
}
