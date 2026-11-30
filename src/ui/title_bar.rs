//! A window's title bar where the app draws its decorations, as GNOME has
//! them on Wayland: dragging it moves the window, and it has the window's
//! buttons. The player window's toolbar is its title bar; Settings' pane
//! title is theirs; About and the gallery have a strip of their own. Where
//! the system draws the decorations, as macOS, X11 and most other Wayland
//! desktops do, the title bar is the system's.

use gpui::prelude::*;
use gpui::{App, ClickEvent, Decorations, Div, MouseButton, SharedString, Window, div};

use crate::ui::components::Button;
use crate::ui::theme::Theme;
use crate::ui::theme::layout::TOOLBAR_HEIGHT;
use crate::ui::theme::text::TextStyle;

/// The buttons a window has besides close.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Controls {
    pub minimize: bool,
    pub maximize: bool,
}

impl Controls {
    /// Minimize and maximize, as a window that resizes has.
    pub const ALL: Self = Self {
        minimize: true,
        maximize: true,
    };
    /// None, as About, which neither resizes nor minimizes, has.
    pub const CLOSE_ONLY: Self = Self {
        minimize: false,
        maximize: false,
    };
}

/// Whether the app draws `window`'s decorations.
pub fn drawn_by_app(window: &Window) -> bool {
    matches!(window.window_decorations(), Decorations::Client { .. })
}

/// `element`, pressing which moves its window, as a title bar does.
pub fn moves_window<E: InteractiveElement>(element: E) -> E {
    element.on_mouse_down(MouseButton::Left, |_, window, _| {
        window.start_window_move();
    })
}

/// The window's buttons, as `controls` has them, then close, which `close`
/// does.
pub fn window_buttons(
    controls: Controls,
    theme: &Theme,
    close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .when(controls.minimize, |this| {
            this.child(
                Button::icon("minimize-window", "window-min")
                    .icon_color(theme.text_muted)
                    .on_click(|_, window, _| window.minimize_window()),
            )
        })
        .when(controls.maximize, |this| {
            this.child(
                Button::icon("zoom-window", "window-max")
                    .icon_color(theme.text_muted)
                    .on_click(|_, window, _| window.zoom_window()),
            )
        })
        .child(
            Button::icon("close-window", "close")
                .icon_color(theme.text_muted)
                .on_click(close),
        )
}

/// A strip across the top of a window with no title of its own, where the
/// app draws its decorations: `title`, if any, on its left where dragging
/// moves the window, then the window's buttons, close closing it.
pub fn title_bar(
    title: Option<SharedString>,
    controls: Controls,
    window: &Window,
    theme: &Theme,
) -> Option<Div> {
    drawn_by_app(window).then(|| {
        let title = div()
            .id("title-bar")
            .debug_selector(|| "title-bar".into())
            .flex_1()
            .h_full()
            .flex()
            .items_center()
            .px_2()
            .text_title()
            .children(title);
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .h(TOOLBAR_HEIGHT)
            .px_2()
            .child(moves_window(title))
            .child(window_buttons(controls, theme, |_, window, _| {
                window.remove_window();
            }))
    })
}

#[cfg(test)]
#[path = "tests/title_bar.rs"]
mod tests;
