//! Draws the toolbar of a window, on systems where the app has no menu bar.
//!
//! The toolbar has buttons that open media and control all blocks, and shows
//! how many files and streams are open. If the app draws the frame of the
//! window, the toolbar is also its title bar. The user can then drag the
//! window by the toolbar, and the window buttons are at its end.
//!
//! In full screen, the toolbar shows over the video when the pointer reaches
//! the top edge of the screen. It hides again when the pointer leaves the
//! toolbar.

use gpui::prelude::*;
use gpui::{AnyElement, App, ClickEvent, Context, Div, Entity, Pixels, Window, div};
use serde_json::Value;

use super::player_window_view::{button_on, on_material};
use super::{PlayerWindowView, all};
use crate::api::{self, Invocation, Run};
use crate::block::Block;
use ui::components::{Button, ButtonVariant};
use ui::frame::{self, buttons_room, drawn_by_app, moves_window};
use ui::theme::Theme;
use ui::theme::layout::{COMPACT_WIDTH, TOOLBAR_HEIGHT, TOOLBAR_REVEAL};

/// The toolbar's own part of drawing a window.
#[derive(Default)]
pub(super) struct ToolbarView {
    /// In full screen, the toolbar shows over the video: the mouse reached
    /// the screen's top edge and hasn't left the toolbar since.
    pub(super) over_video: bool,
}

impl PlayerWindowView {
    pub(super) fn render_toolbar(
        &self,
        window: &mut Window,
        cx: &Context<Self>,
        theme: &Theme,
    ) -> impl IntoElement {
        let client_decorated = drawn_by_app(window);
        // Nothing moves a window in full screen.
        let moves = client_decorated && !window.is_fullscreen();
        let player_window = self.player_window.read(cx);
        let count = player_window.blocks().len();
        // What Play/Pause All pauses: a block playing in any window.
        let playing = player_window.any_playing(cx)
            || all::playing_elsewhere(window.window_handle().window_id(), cx);
        let compact = window.viewport_size().width < COMPACT_WIDTH;
        let status = status(player_window.blocks(), cx);
        let variant = button_on(window);

        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(TOOLBAR_HEIGHT)
            .px_2()
            .when(client_decorated, |this| this.pr(buttons_room(true, window)))
            .border_b_1()
            .border_color(theme.border)
            .when(!on_material(window), |this| this.bg(theme.surface))
            .child(tool(
                compact,
                variant,
                "open",
                "plus",
                "Open…",
                cx.listener(|this, _, _, cx| this.send("window.open_files", Value::Null, cx)),
            ))
            .child(tool(
                compact,
                variant,
                "open-url",
                "link",
                "Open URL…",
                cx.listener(|this, _, _, cx| this.send("window.open_url", Value::Null, cx)),
            ))
            .when(count > 0, |this| {
                this.child(tool(
                    compact,
                    variant,
                    "play-pause-all",
                    if playing { "pause" } else { "play" },
                    if playing { "Pause all" } else { "Play all" },
                    |_, _, cx| api::dispatch(Invocation::new("app.playback.play_pause"), cx),
                ))
                .child(tool(
                    compact,
                    variant,
                    "restart-all",
                    "replay",
                    "Restart all",
                    |_, _, cx| api::dispatch(Invocation::new("app.playback.restart"), cx),
                ))
                .child(tool(
                    compact,
                    variant,
                    "close-all",
                    "close",
                    "Close all",
                    cx.listener(|this, _, _, cx| this.send("block.close_all", Value::Null, cx)),
                ))
            })
            .child(
                // Empty toolbar space moves the window when we draw our own decorations.
                div()
                    .id("drag-area")
                    .debug_selector(|| "drag-area".into())
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_end()
                    .px_2()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .when(moves, moves_window)
                    .children(status),
            )
            .child(
                Button::icon("settings", "settings")
                    .icon_color(theme.text_muted)
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(Run::command("app.settings.open")), cx)
                    }),
            )
    }

    /// The toolbar in full screen, over the video at the screen's top, with
    /// the window's buttons, which the frame leaves it there.
    pub(super) fn render_toolbar_over_video(
        &self,
        window: &mut Window,
        cx: &Context<Self>,
        theme: &Theme,
    ) -> Div {
        let client_decorated = drawn_by_app(window);
        div()
            .debug_selector(|| "toolbar-over-video".into())
            .absolute()
            .top_0()
            .left_0()
            .w_full()
            .occlude()
            .child(self.render_toolbar(window, cx, theme))
            .when(client_decorated, |this| {
                this.child(frame::buttons(true, true, theme))
            })
    }
}

/// What is open, `blocks`, as the toolbar says it: how many files and
/// streams; nothing where nothing is, as the empty window shows.
fn status(blocks: &[Entity<Block>], cx: &App) -> Option<String> {
    let count = blocks.len();
    let streams = blocks
        .iter()
        .filter(|block| block.read(cx).player().is_network())
        .count();
    let plural = |n: usize, one: &str, many: &str| match n {
        1 => format!("1 {one}"),
        n => format!("{n} {many}"),
    };
    Some(match (count - streams, streams) {
        (0, 0) => return None,
        (files, 0) => plural(files, "file", "files"),
        (0, streams) => plural(streams, "stream", "streams"),
        (files, streams) => format!(
            "{} · {}",
            plural(files, "file", "files"),
            plural(streams, "stream", "streams")
        ),
    })
}

/// Whether the toolbar shows over the video in full screen, the pointer
/// `y` from the screen's top and the toolbar `shown` till then: from when
/// the pointer reaches the top edge till it leaves the toolbar.
pub(super) fn shows_over_video(shown: bool, y: Pixels) -> bool {
    y <= TOOLBAR_REVEAL || (shown && y < TOOLBAR_HEIGHT)
}

/// A toolbar button. Narrow windows show just its icon so the toolbar still fits.
fn tool(
    compact: bool,
    variant: ButtonVariant,
    id: &'static str,
    icon: &'static str,
    label: &'static str,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    if compact {
        Button::icon(id, icon).on_click(on_click).into_any_element()
    } else {
        Button::new(id, label)
            .variant(variant)
            .icon_left(icon)
            .on_click(on_click)
            .into_any_element()
    }
}

// macOS has a menu bar instead.
#[cfg(all(test, not(target_os = "macos")))]
#[path = "tests/toolbar_view.rs"]
mod tests;
