//! Plays: how a window goes full screen, as the window says.

use super::*;
use crate::{Context, Empty, IntoElement, Render, TestAppContext, VisualTestContext};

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
