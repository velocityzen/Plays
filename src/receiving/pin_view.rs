//! The PIN window, which shows when another Plays wants to pair with this one
//! to cast here.
//!
//! The user types the PIN on the other Plays. The window shows the name that
//! the other Plays gave, but nothing proves that name. The window does not
//! take the keyboard while something plays or is cast. The Cancel button and
//! closing the window both refuse the pairing. The window closes when the PIN
//! is tried, or when the other Plays goes away.

use gpui::prelude::*;
use gpui::{
    App, Bounds, Context, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions, div,
};

use super::Receiving;
use crate::app::{self, Awake};
use crate::player_window::float_with_players;
use crate::screens;
use ui::APP_ID;
use ui::components::{Button, Icon};
use ui::frame::{framed, title_bar};
use ui::theme::Theme;
use ui::theme::layout::TRAFFIC_LIGHTS;
use ui::theme::pin::WINDOW_SIZE;
use ui::theme::text::TextStyle;

/// The view of the PIN window.
pub struct PinView {
    pin: String,
    /// What the Plays that asks is called, as it says.
    from: String,
}

impl PinView {
    /// Opens the PIN window in front, on the screen in use.
    ///
    /// `from` is the name that the other Plays gave, if any. Returns `None` if
    /// the window cannot open.
    pub fn open_window(
        pin: String,
        from: Option<String>,
        cx: &mut App,
    ) -> Option<WindowHandle<Self>> {
        let from = from.unwrap_or_else(|| "Another Plays".to_owned());
        let mac = cfg!(target_os = "macos");
        let screen = screens::in_use(cx);
        let opened = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    screen,
                    WINDOW_SIZE,
                    cx,
                ))),
                display_id: screen,
                titlebar: Some(TitlebarOptions {
                    title: Some(format!("Pair with {from}").into()),
                    appears_transparent: mac,
                    traffic_light_position: mac.then_some(TRAFFIC_LIGHTS),
                }),
                is_resizable: false,
                is_minimizable: false,
                app_id: Some(APP_ID.into()),
                focus: takes_keyboard(cx),
                ..Default::default()
            },
            |window, cx| {
                // Closed by hand, it's turned down.
                window.on_window_should_close(cx, |_, cx| {
                    Receiving::refuse_pairing(cx);
                    true
                });
                cx.new(|_| Self { pin, from })
            },
        );
        match opened {
            Ok(handle) => {
                float_with_players(cx);
                Some(handle)
            }
            Err(err) => {
                log::error!("could not show the PIN: {err:#}");
                None
            }
        }
    }

    /// Returns the PIN that the window shows.
    #[cfg(test)]
    pub fn pin(&self) -> &str {
        &self.pin
    }
}

/// Whether the window takes the keyboard as it opens: not while something
/// plays or is cast, as anyone on the network has it open.
fn takes_keyboard(cx: &App) -> bool {
    app::playing(cx) == Awake::Nothing
}

impl Render for PinView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(window, cx);
        let bar =
            title_bar(None, false, window).map(|bar| bar.absolute().top_0().left_0().right_0());
        let pin = div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_2()
            .px_6()
            .bg(theme.background)
            .text_color(theme.text)
            .font_family(theme.font.clone())
            .child(Icon::new("cast").color(theme.accent))
            .child(
                div()
                    .debug_selector(|| "receiving-pin-title".into())
                    .text_title()
                    .text_center()
                    .child(format!("Pair with {}", self.from)),
            )
            .child(
                div()
                    .debug_selector(|| "receiving-pin-asks".into())
                    .text_sm()
                    .text_center()
                    .text_color(theme.text_muted)
                    .child(format!(
                        "{} asks to cast here. Type this PIN on it.",
                        self.from
                    )),
            )
            .child(
                div()
                    .debug_selector(|| "receiving-pin".into())
                    .text_display()
                    .child(self.pin.clone()),
            )
            .child(
                div()
                    .pt_2()
                    .child(Button::new("receiving-pin-cancel", "Cancel").on_click(
                        |_, window, cx| {
                            Receiving::refuse_pairing(cx);
                            window.remove_window();
                        },
                    )),
            )
            .children(bar);
        framed(pin, false, window, &theme)
    }
}

#[cfg(test)]
#[path = "tests/pin_view.rs"]
mod tests;
