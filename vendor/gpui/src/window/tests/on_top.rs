//! Plays: a window kept above other apps' windows, as the window says.

use super::*;
use crate::{Context, Empty, IntoElement, Render, TestAppContext, VisualTestContext};

/// Draws nothing.
struct Blank;

impl Render for Blank {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// A window is among other apps' windows till it is kept on top, and back
/// among them once it is not.
#[crate::test]
fn a_window_is_on_top_while_it_is_kept_there(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Blank);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.update(|window, _| {
        assert!(!window.is_on_top());
        window.set_on_top(true);
        assert!(window.is_on_top());
        window.set_on_top(false);
        assert!(!window.is_on_top(), "back among the others");
    });
}

/// Where only macOS leaves windows out, a window is in Mission Control,
/// on top or not.
#[crate::test]
fn a_window_is_in_mission_control_on_top_or_not(cx: &mut TestAppContext) {
    let window = cx.add_window(|_, _| Blank);
    let mut cx = VisualTestContext::from_window(window.into(), cx);
    cx.update(|window, _| {
        assert!(window.is_in_mission_control());
        window.set_on_top(true);
        assert!(window.is_in_mission_control());
    });
}
