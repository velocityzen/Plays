//! Draws the content of an empty window: the logo of the app, and two buttons
//! that open media.
//!
//! The user can drag the window by any place except the buttons. If nobody
//! uses the window for some time, the logo moves around in it (`screensaver`).

use std::time::Instant;

use gpui::prelude::*;
use gpui::{
    Context, Div, ExternalPaths, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, Window, div, svg,
};

use serde_json::Value;

use super::player_window_view::{Hooks as _, button_on};
use super::screensaver::{Screensaver, measure, note_home, note_room};
use super::{CONTENT_GROUP, PlayerWindowView, toolbar_space};
use crate::assets::LOGO;
use crate::block::move_window_once_dragged;
use ui::components::Button;
use ui::theme::Theme;
use ui::theme::layout::{
    EMPTY_GAP, EMPTY_WIDTH, LOGO_DROP_OPACITY, LOGO_MAX, LOGO_OPACITY, LOGO_SCALE,
};

/// The empty window's own part of drawing a window.
pub(super) struct EmptyView {
    /// Where it was pressed, while that may yet move the window.
    press: Option<Point<Pixels>>,
    /// Left alone, its logo bounces about.
    pub(super) screensaver: Screensaver,
}

impl EmptyView {
    /// The empty window, as it opens at `now`.
    pub(super) fn new(now: Instant) -> Self {
        Self {
            press: None,
            screensaver: Screensaver::new(now),
        }
    }
}

impl PlayerWindowView {
    /// The app's logo, as large as the window allows, with the open
    /// buttons under it, side by side and alike.
    pub(super) fn render_empty(
        &mut self,
        theme: &Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (open_shortcut, url_shortcut) = if cfg!(target_os = "macos") {
            ("⌘O", "⇧⌘O")
        } else {
            ("Ctrl+O", "Shift+Ctrl+O")
        };
        let viewport = window.viewport_size();
        let shorter = viewport.width.min(viewport.height - toolbar_space(window));
        let accent = theme.accent;
        let size = (shorter * LOGO_SCALE).min(LOGO_MAX);
        let frame = self.screensaver_frame(size, window, cx);
        let this = cx.entity().downgrade();

        let logo = svg()
            .path(LOGO)
            .id("logo")
            .debug_selector(|| "logo".into())
            .flex_none()
            .size(size)
            .text_color(
                frame
                    .color
                    .unwrap_or_else(|| theme.text.opacity(LOGO_OPACITY)),
            )
            .group_drag_over::<ExternalPaths>(CONTENT_GROUP, move |style| {
                style.text_color(accent.opacity(LOGO_DROP_OPACITY))
            })
            // Clicked in its place, it takes its next color; out, a click
            // only brings it back.
            .when(frame.logo_at.is_none(), |logo| {
                logo.on_click(cx.listener(|this, _, _, cx| this.logo_clicked(cx)))
            });
        // Its place keeps the buttons where they are while it's out of it.
        let place = div()
            .relative()
            .flex_none()
            .size(size)
            .child(measure(this.clone(), note_home));
        let (place, out) = match frame.logo_at {
            None => (place.child(logo), None),
            Some(at) => (place, Some(logo.absolute().left(at.x).top(at.y))),
        };

        // Two columns alike, each as wide as the wider button, as one whose
        // shortcut is spelled out, Ctrl+Shift+O, needs. A press on them is
        // their own, not the window's. Faded out, they take none.
        let variant = button_on(window);
        let buttons = div()
            .opacity(frame.buttons)
            .when(frame.buttons <= 0., Styled::invisible)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .min_w(EMPTY_WIDTH)
            .grid()
            .grid_cols(2)
            .gap_2()
            .child(
                Button::new("open-empty", "Open")
                    .variant(variant)
                    .wide()
                    .shortcut(open_shortcut)
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send("window.open_files", Value::Null, cx);
                    })),
            )
            .child(
                Button::new("open-url-empty", "Open URL")
                    .variant(variant)
                    .wide()
                    .shortcut(url_shortcut)
                    .justify_center()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.send("window.open_url", Value::Null, cx);
                    })),
            );

        let empty = div()
            .debug_selector(|| "empty".into())
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(EMPTY_GAP);
        self.move_window_by(empty, window, cx)
            .child(measure(this, note_room))
            .child(place)
            .child(buttons)
            .children(out)
    }

    /// Let a press on `empty`, dragged, move the window; not in full
    /// screen, where it stays put.
    fn move_window_by(&self, empty: Div, window: &Window, cx: &mut Context<Self>) -> Div {
        if window.is_fullscreen() {
            return empty;
        }
        empty
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, _| {
                    this.empty.press = Some(event.position);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, _| this.empty.press = None),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, _| {
                if move_window_once_dragged(&mut this.empty.press, event, window) {
                    this.hooks.moved_window();
                }
            }))
    }
}
